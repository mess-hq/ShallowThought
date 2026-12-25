//! How each ending and each limit is recorded, for both phases.

use std::fs;
use std::path::Path;
use std::time::Duration;

use super::super::Control;
use super::super::backend::Usage;
use super::super::phase::{Admitted, Attempt, Outcome, Step};
use super::double::Bench;
use super::{CLEAN, at_least_one, ending};
use crate::experiment::bundle::digest;
use crate::experiment::execution::diagnostics::Boundary;
use crate::experiment::execution::{Cleanup, Phase, Status};

const CONFIRMED: Cleanup = Cleanup::Confirmed;
const LIMITED: (Status, Option<u32>, Cleanup) = (Status::ResourceLimit, None, CONFIRMED);

#[test]
fn one_build_serves_separate_runs_and_is_then_disposed_of() {
    let source = "/bin/cat; /bin/cat scratch >&2; echo used > scratch";
    let mut bench = Bench::new(&[source]);
    let built = bench.build("b1", source);
    let artifact = built.artifact.unwrap();
    assert_eq!(ending(&built.record), CLEAN);
    assert_eq!(
        built.record.artifact_sha256.as_deref(),
        Some(artifact.sha256())
    );
    assert_eq!(built.record.input_sha256, None);
    assert_eq!(built.evidence.launches.len(), 2);

    for (attempt, input) in [("r1", r#"{"n":0}"#), ("r2", r#"{"n":1}"#)] {
        let ran = bench.run(attempt, &artifact, input);
        assert_eq!(ending(&ran.record), CLEAN);
        assert_eq!(ran.record.stdout, input.as_bytes());
        // The second run would show what the first one left in scratch.
        assert_eq!(ran.record.stderr, b"");
        assert_eq!(ran.record.source_sha256, built.record.source_sha256);
        assert_eq!(ran.record.artifact_sha256, built.record.artifact_sha256);
        assert_eq!(ran.evidence.scratch_bytes, Some(5));
        assert!(ran.evidence.scratch_allocated.is_some());
        assert_eq!(ran.evidence.retained, None);
        assert_eq!(bench.leftovers(), 0);
    }

    assert_eq!(bench.launches(), 4);
    let path = artifact.path();
    artifact.dispose().unwrap();
    assert!(!path.exists());
}

#[test]
fn exits_signals_and_raw_bytes_are_recorded_as_they_happened() {
    let cases = [
        (r"printf '\377'", CLEAN, &[255][..]),
        (
            r"printf no; exit 7",
            (Status::Exit, Some(7), CONFIRMED),
            b"no",
        ),
        (
            r"printf no; kill -TERM $$",
            (Status::Signal, Some(15), CONFIRMED),
            b"no",
        ),
    ];

    for (source, expected, stdout) in cases {
        let mut bench = Bench::new(&[source]);
        let artifact = bench.artifact("b1", source);
        let ran = bench.run("r1", &artifact, "{}");
        assert_eq!(ending(&ran.record), expected, "{source}");
        assert_eq!(ran.record.stdout, stdout, "{source}");
        assert!(!ran.record.truncated);
        // The double never measures. Unknown is null, not zero.
        assert_eq!((ran.record.cpu_ms, ran.record.peak_bytes), (None, None));
    }
}

#[test]
fn a_failed_step_of_a_build_leaves_no_handle() {
    for (source, launches) in [
        ("#compile echo undefined; exit 2", 1),
        ("#link echo undefined; exit 2", 2),
    ] {
        let mut bench = Bench::new(&[source]);
        let built = bench.build("b1", source);
        assert_eq!(ending(&built.record), (Status::Exit, Some(2), CONFIRMED));
        assert_eq!(built.record.stdout, b"undefined\n");
        assert_eq!(built.record.artifact_sha256, None);
        assert!(built.artifact.is_none());
        assert_eq!(bench.launches(), launches);
        assert_eq!(bench.leftovers(), 0);
    }

    // A linker that claims success without a program.
    let source = "#link exit 0";
    let mut bench = Bench::new(&[source]);
    let built = bench.build("b1", source);
    assert_eq!(ending(&built.record), (Status::IoError, None, CONFIRMED));
    assert!(built.artifact.is_none());
    // Both launches ended well, so only the reason explains the failure.
    let reason = built.evidence.reason.unwrap();
    assert!(reason.contains("the linker left no program"), "{reason}");
}

#[test]
fn a_stream_at_its_cap_is_whole_and_one_byte_more_is_not() {
    for redirect in ["", ">&2"] {
        for (count, status) in [(4096, Status::Exit), (4097, Status::OutputLimit)] {
            let run = format!("printf '%0{count}d' 0 {redirect}");
            let compile = format!("#compile {run}");
            let mut bench = Bench::new(&[&run, &compile]);
            let built = bench.build("b1", &compile).record;
            let artifact = bench.artifact("b2", &run);
            let ran = bench.run("r1", &artifact, "{}").record;

            for record in [built, ran] {
                let stream = if redirect.is_empty() {
                    &record.stdout
                } else {
                    &record.stderr
                };

                assert_eq!(record.status, status, "{count} {redirect}");
                assert!(stream.len() == 4096 && stream.iter().all(|byte| *byte == b'0'));
                assert_eq!(record.truncated, count > 4096);
                assert_eq!(record.cleanup, CONFIRMED);
            }
        }
    }

    // A generous request still stops at the contract's own cap.
    let source = "printf '%065537d' 0";
    let mut bench = Bench::new(&[source]);
    bench.limits.stdout_bytes = at_least_one(1 << 20);
    let artifact = bench.artifact("b1", source);
    let ran = bench.run("r1", &artifact, "{}");
    assert_eq!(ran.record.status, Status::OutputLimit);
    assert_eq!(ran.record.stdout.len(), 65_536);
    assert_eq!(ran.record.limits.stdout_bytes.get(), 1 << 20);
    assert_eq!(ran.evidence.effective.unwrap().stdout_bytes.get(), 65_536);
}

#[test]
fn a_timeout_keeps_a_convincing_answer_and_stays_a_timeout() {
    let source = r#"printf '{"checks":[]}'; exec /bin/sleep 60"#;
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);

    // A busy host may need longer until the program gets to its answer.
    for wall in [500, 5_000, 30_000] {
        bench.limits.wall_ms = at_least_one(wall);
        let ran = bench.run(&format!("r{wall}"), &artifact, "{}").record;
        assert_eq!(ending(&ran), (Status::Timeout, None, CONFIRMED));
        assert!(!ran.truncated && ran.elapsed_ms >= wall);

        if !ran.stdout.is_empty() {
            assert_eq!(ran.stdout, br#"{"checks":[]}"#);
            return;
        }
    }

    panic!("the program never answered");
}

#[test]
fn both_launches_of_a_build_share_one_wall_clock() {
    let source = "#compile /bin/sleep 0.6\n#link /bin/sleep 0.6\nexit 0";
    let mut bench = Bench::new(&[source]);
    bench.limits.wall_ms = at_least_one(1_000);
    let built = bench.build("b1", source);
    // Neither launch takes that long alone.
    assert_eq!(ending(&built.record), (Status::Timeout, None, CONFIRMED));
    assert!(built.artifact.is_none());
}

#[test]
fn measured_use_beyond_a_limit_stops_the_program() {
    let hang = "exec /bin/sleep 60";
    let compile = "#compile exec /bin/sleep 60";

    let usage = |seconds, peak_bytes| {
        Some(Usage {
            cpu: Duration::from_secs(seconds),
            peak_bytes,
        })
    };

    for (used, reason) in [
        (usage(11, 1), "CPU limit exceeded"),
        (usage(1, 65 << 20), "memory limit exceeded"),
    ] {
        let mut bench = Bench::new(&[hang, compile]);
        let artifact = bench.artifact("b1", hang);
        bench.runner.backend().usage.set(used);
        let built = bench.build("b2", compile);
        let ran = bench.run("r1", &artifact, "{}");
        assert!(built.artifact.is_none());

        for (record, evidence) in [(built.record, built.evidence), (ran.record, ran.evidence)] {
            assert_eq!(ending(&record), LIMITED);
            assert_eq!(evidence.launches[0].end, reason);
            assert_eq!(record.peak_bytes, used.map(|used| used.peak_bytes));
        }
    }
}

#[test]
fn both_launches_of_a_build_draw_on_one_cpu_budget() {
    let source = "exit 0";
    let mut bench = Bench::new(&[source]);
    // Six of ten seconds each. Neither launch exceeds the limit alone.
    bench.runner.backend().usage.set(Some(Usage {
        cpu: Duration::from_secs(6),
        peak_bytes: 1,
    }));
    let built = bench.build("b1", source);
    assert_eq!(ending(&built.record), LIMITED);
    assert_eq!(built.record.cpu_ms, Some(12_000));
    assert_eq!(bench.launches(), 2);
}

#[test]
fn losing_a_required_measurement_stops_the_program() {
    let source = "exec /bin/sleep 60";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    bench.runner.backend().unmeasurable.set(true);
    let ran = bench.run("r1", &artifact, "{}");
    assert_eq!(ending(&ran.record), (Status::IoError, None, CONFIRMED));
    assert_eq!(ran.record.cpu_ms, None);
}

#[test]
fn the_kernel_bounds_scratch_for_the_whole_phase() {
    // Replace the shell, which would catch the signal and report an exit.
    let fill = "exec /bin/cat > scratch";
    let half = format!(
        "#compile /bin/cat evaluator.go > main.a; exit 0\n\
         #link exec /bin/cat evaluator.go > linked\n{}",
        "#".repeat(600)
    );
    let mut bench = Bench::new(&[fill, &half]);
    let artifact = bench.artifact("b1", fill);
    bench.limits.scratch_bytes = at_least_one(1000);
    let ran = bench.run("r1", &artifact, &" ".repeat(1000));
    assert_eq!(ending(&ran.record), CLEAN);
    let ran = bench.run("r2", &artifact, &" ".repeat(1001));
    assert_eq!(ending(&ran.record), LIMITED);
    assert_eq!(ran.evidence.scratch_bytes, Some(1000));

    // The object file already took more than half of the budget.
    let built = bench.build("b2", &half);
    assert_eq!(ending(&built.record), LIMITED);
    assert_eq!(built.evidence.launches.len(), 2);
    assert_eq!(built.evidence.scratch_bytes, Some(1000));
}

/// macOS compares this limit with the offset of the descriptor, and appending
/// starts elsewhere. Linux stops the same programs itself.
#[test]
fn appending_past_the_scratch_limit_is_no_clean_exit() {
    let append =
        |ending: &str| format!("for i in 1 2 3; do printf '%0600d' 0 >> scratch; done; {ending}");
    let endings = ["exit 0", "exit 3", "kill -TERM $$"].map(append);
    let mut bench = Bench::new(&endings.each_ref().map(String::as_str));

    for (i, source) in endings.iter().enumerate() {
        let artifact = bench.artifact(&format!("b{i}"), source);
        bench.limits.scratch_bytes = at_least_one(1000);
        let ran = bench.run(&format!("r{i}"), &artifact, "{}");
        assert_eq!(ending(&ran.record), LIMITED, "{source}");
        assert_eq!(ran.evidence.launches[0].end, "scratch limit exceeded");
        assert!(ran.evidence.scratch_bytes.unwrap() >= 1000);
        bench.limits.scratch_bytes = at_least_one(1 << 20);
    }

    // The last byte of the limit is still the program's.
    let artifact = bench.artifact("exact", &endings[0]);
    bench.limits.scratch_bytes = at_least_one(1800);
    let ran = bench.run("full", &artifact, "{}");
    assert_eq!(ending(&ran.record), CLEAN);
    assert_eq!(ran.evidence.scratch_bytes, Some(1800));
}

/// Waiting for its exit would leave the disk to the program until then.
#[test]
fn a_program_past_its_scratch_limit_does_not_run_on() {
    let source = "for i in 1 2 3; do printf '%0600d' 0 >> scratch; done; exec /bin/sleep 60";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    bench.limits.scratch_bytes = at_least_one(1000);
    let ran = bench.run("r1", &artifact, "{}");
    assert_eq!(ending(&ran.record), LIMITED);
    assert_eq!(ran.evidence.launches[0].end, "scratch limit exceeded");
}

#[test]
fn both_launches_of_a_build_are_held_to_one_scratch_limit() {
    let append = |file: &str| format!("for i in 1 2 3; do printf '%0300d' 0 >> {file}; done");
    let compile = format!("#compile {}; exit 0", append("main.a"));
    // 900 bytes each. Neither launch exceeds the limit alone.
    let link = format!("{compile}\n#link {}; exit 0", append("linked"));
    let mut bench = Bench::new(&[&compile, &link]);

    for (attempt, source, limit, launches) in [("b1", &compile, 800, 1), ("b2", &link, 1300, 2)] {
        bench.limits.scratch_bytes = at_least_one(limit);
        let built = bench.build(attempt, source);
        assert_eq!(ending(&built.record), LIMITED, "{source}");
        assert!(built.artifact.is_none());
        assert_eq!(built.evidence.launches.len(), launches);
        assert!(built.evidence.scratch_bytes.unwrap() >= limit);
    }
}

/// Nobody can say that such a program kept to its limit.
#[test]
fn scratch_that_cannot_be_measured_is_no_clean_exit() {
    for ends in ["exit 0", "exec /bin/sleep 60"] {
        let source = format!("/bin/rm scratch; {ends}");
        let mut bench = Bench::new(&[&source]);
        let artifact = bench.artifact("b1", &source);
        let ran = bench.run("r1", &artifact, "{}");
        assert_eq!(ending(&ran.record), (Status::IoError, None, CONFIRMED));
        assert_eq!(ran.evidence.scratch_bytes, None);
        let reason = ran.evidence.reason.unwrap();
        assert!(reason.contains("cannot measure scratch"), "{reason}");
    }
}

/// One run that lets the test look at scratch between its end and the record.
fn run_then(source: &str, meanwhile: impl FnOnce(&Path)) -> Outcome {
    let bench = Bench::new(&[]);
    let control = Control {
        cancel: &bench.cancel,
        deadline: bench.deadline,
    };
    let admitted = Admitted {
        limits: bench.limits,
        boundary: Boundary::default(),
    };
    let backend = bench.runner.backend();
    let home = bench.runner.home();
    let mut attempt = Attempt::open(backend, &control, Phase::Run, admitted, home).unwrap();
    attempt.put("built", source.as_bytes()).unwrap();
    let last = attempt.launch(Step {
        name: "artifact",
        program: attempt.dir().join("built"),
        sha256: &digest(source.as_bytes()),
        origin: "artifact",
        args: vec![],
        writable: "scratch",
        library: None,
        stdin: None,
    });
    meanwhile(&attempt.dir().join("scratch"));
    attempt.finish(last)
}

/// The size on record is the one that was held to the limit. A file that is
/// lost afterwards takes nothing away from it.
#[test]
fn a_clean_exit_states_the_scratch_it_was_checked_with() {
    let outcome = run_then("echo used > scratch", |scratch| {
        fs::remove_file(scratch).unwrap();
    });
    assert_eq!(outcome.observation.status, Status::Exit);
    assert_eq!(outcome.evidence.scratch_bytes, Some(5));
    assert!(outcome.evidence.scratch_allocated.is_some());
}

/// Until its group is stopped, a program that has exited can leave a child
/// that is still writing.
#[test]
fn scratch_is_measured_once_nothing_can_write_any_more() {
    let source = "while :; do echo x; done >> scratch &
        while [ ! -s scratch ]; do :; done; exit 0";
    let mut left = 0;
    let outcome = run_then(source, |scratch| {
        left = fs::metadata(scratch).unwrap().len()
    });
    assert_eq!(outcome.observation.status, Status::Exit);
    assert_eq!(outcome.evidence.scratch_bytes, Some(left));
}
