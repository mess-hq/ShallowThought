//! Requests that must launch nothing, each with its own reason.

use std::fs;
use std::num::NonZeroU64;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::super::admission::InvalidAttempt;
use super::super::backend::Usage;
use super::super::policy::CEILINGS;
use super::super::{Built, Ran};
use super::double::Bench;
use super::{at_least_one, ending};
use crate::experiment::bundle::digest;
use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Cleanup, Limits, Phase, Record, Status};

const SOURCE: &str = "exit 0";

fn refused(record: &Record, evidence: &Diagnostics, status: Status, reason: &str) {
    assert_eq!(
        ending(record),
        (status, None, Cleanup::NotStarted),
        "{reason}"
    );
    assert_eq!((record.elapsed_ms, record.cpu_ms), (0, None));
    let said = evidence.reason.as_ref().unwrap();
    assert!(said.contains(reason), "{said}");
    // Nothing was held to anything, so nothing may read as if it had been.
    assert_eq!((&evidence.boundary, evidence.effective), (&None, None));
}

fn no_build(built: &Built, status: Status, reason: &str) {
    refused(&built.record, &built.evidence, status, reason);
    assert!(built.artifact.is_none() && built.record.artifact_sha256.is_none());
}

fn no_run(ran: &Ran, status: Status, reason: &str) {
    refused(&ran.record, &ran.evidence, status, reason);
}

#[test]
fn unidentified_or_unreviewed_sources_are_never_compiled() {
    let mut bench = Bench::new(&[SOURCE]);
    let sha256 = digest(SOURCE.as_bytes());

    let changed = bench.build_as("b1", b"exit 1", &sha256);
    no_build(&changed, Status::Unavailable, "do not match");
    // The record names the bytes at hand, never the claim about them.
    assert_eq!(changed.record.source_sha256, digest(b"exit 1"));

    let unknown = bench.build("b2", "exit 1");
    no_build(&unknown, Status::Unavailable, "not a reviewed fixture");

    let invalid = bench.build_as("b3", &[0xff], &digest(&[0xff]));
    no_build(&invalid, Status::Unavailable, "not UTF-8");

    let large = vec![b' '; 64 * 1024 + 1];
    let large = bench.build_as("b4", &large, &digest(&large));
    no_build(&large, Status::Unavailable, "too large");
    assert_eq!(bench.launches(), 0);
}

#[test]
fn stale_versions_and_changed_tools_are_refused_with_the_selection_recorded() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("b1", SOURCE);
    let current = bench.pins.clone();
    let launches = bench.launches();

    for stale in ["runner", "toolchain", "policy"] {
        bench.pins = current.clone();

        let pin = match stale {
            "runner" => &mut bench.pins.runner,
            "toolchain" => &mut bench.pins.toolchain,
            _ => &mut bench.pins.policy,
        };

        *pin = "earlier".into();
        let built = bench.build(&format!("b-{stale}"), SOURCE);
        no_build(&built, Status::Unavailable, stale);
        let ran = bench.run(&format!("r-{stale}"), &artifact, "{}");
        no_run(&ran, Status::Unavailable, stale);
        let selected = [
            &ran.record.runner,
            &ran.record.toolchain,
            &ran.record.policy,
        ];
        assert_eq!(selected.iter().filter(|pin| **pin == "earlier").count(), 1);
    }

    bench.pins = current;
    fs::write(bench.root.path().join("toolchain/std/fmt.a"), "other").unwrap();
    let built = bench.build("b2", SOURCE);
    no_build(&built, Status::Unavailable, "toolchain changed");
    assert_eq!(bench.launches(), launches);
}

#[test]
fn a_missing_control_refuses_its_own_phase() {
    let mut bench = Bench::new(&[SOURCE]);
    bench.runner.backend().missing.set(Some(Phase::Build));
    let built = bench.build("b1", SOURCE);
    no_build(&built, Status::Unavailable, "no control for Build");
    assert_eq!(bench.launches(), 0);

    bench.runner.backend().missing.set(Some(Phase::Run));
    let artifact = bench.artifact("b2", SOURCE);
    let ran = bench.run("r1", &artifact, "{}");
    no_run(&ran, Status::Unavailable, "no control for Run");
    assert_eq!(bench.launches(), 2);
}

#[test]
fn a_host_that_cannot_prepare_a_launch_is_unavailable() {
    let mut bench = Bench::new(&[SOURCE]);
    // A link where the identified toolchain had a plain file.
    let archive = bench.root.path().join("toolchain/std/fmt.a");
    fs::remove_file(&archive).unwrap();
    symlink("/dev/null", &archive).unwrap();
    let built = bench.build("b1", SOURCE);
    no_build(&built, Status::Unavailable, "cannot prepare the launch");
    assert_eq!(bench.launches(), 0);
}

#[test]
fn a_launcher_that_fails_is_not_mistaken_for_the_program() {
    // Neither its answer nor its volume may count as the program's.
    for source in [
        "echo plausible; echo 'cannot apply the policy' >&2; exit 0",
        "echo 'cannot apply the policy' >&2; printf '%05000d' 0",
    ] {
        let mut bench = Bench::new(&[source]);
        let artifact = bench.artifact("b1", source);
        bench.runner.backend().unlaunched.set(Some(0));
        let ran = bench.run("r1", &artifact, "{}");
        no_run(&ran, Status::Unavailable, "cannot apply the policy");
        assert_eq!(
            (&ran.record.stdout[..], ran.record.truncated),
            (&b""[..], false)
        );
        assert_eq!(ran.evidence.launches[0].reached, Some(false));
        let built = bench.build("b2", source);
        no_build(&built, Status::Unavailable, "before the program: exit 0");
    }
}

#[test]
fn a_launcher_over_a_limit_is_not_mistaken_for_the_program() {
    let much = super::limits().memory_bytes.get() + 1;

    for (source, cpu, peak_bytes, reason) in [
        ("exec /bin/sleep 60", 11_000, 1, "CPU limit exceeded"),
        // Its memory is gone once the program takes over, so it is no reason.
        ("exit 0", 1, much, "before the program: exit 0"),
    ] {
        let mut bench = Bench::new(&[source]);
        let artifact = bench.artifact("b1", source);
        let double = bench.runner.backend();
        double.unlaunched.set(Some(0));
        double.usage.set(Some(Usage {
            cpu: Duration::from_millis(cpu),
            peak_bytes,
        }));
        let ran = bench.run("r1", &artifact, "{}");
        no_run(&ran, Status::Unavailable, reason);
        assert_eq!(ran.record.peak_bytes, None);
    }
}

#[test]
fn a_linker_that_cannot_start_leaves_the_compiler_on_record() {
    let source = "#compile echo compiled\n#link echo no room >&2; exit 71";
    let mut bench = Bench::new(&[source]);
    bench.runner.backend().unlaunched.set(Some(2));
    bench.runner.backend().usage.set(Some(Usage {
        cpu: Duration::from_secs(1),
        peak_bytes: 7,
    }));
    let built = bench.build("b1", source);
    let measured = (built.record.cpu_ms, built.record.peak_bytes);
    assert_eq!(measured, (Some(1_000), Some(7)), "the compiler alone");
    let ended = (Status::IoError, None, Cleanup::Confirmed);
    assert_eq!(ending(&built.record), ended);
    assert_eq!(built.record.stdout, b"compiled\n");
    assert_eq!(built.record.stderr, b"");
    assert!(built.artifact.is_none());
    let reached: Vec<_> = built.evidence.launches.iter().map(|l| l.reached).collect();
    assert_eq!(reached, [Some(true), Some(false)]);
    let reason = built.evidence.reason.unwrap();
    assert!(reason.contains("exit 71. no room"), "{reason}");
    // The compiler was held to them.
    assert!(built.evidence.boundary.is_some() && built.evidence.effective.is_some());
}

/// A launcher may quote any argument. The evidence is saved and shared.
#[test]
fn a_quoted_private_path_never_reaches_the_evidence() {
    let source = "#link pwd -P >&2; cd ../../toolchain/std; pwd -P >&2; exit 71";
    let mut bench = Bench::new(&[source]);
    bench.runner.backend().unlaunched.set(Some(2));
    let built = bench.build("b1", source);
    let reason = built.evidence.reason.unwrap();
    assert!(reason.ends_with("exit 71. <phase>\n<library>"), "{reason}");
    assert_eq!(built.evidence.launches[1].end, reason);

    // Cut in the middle, the same path would not be recognized.
    let mut bench = Bench::new(&[source]);
    bench.limits.stderr_bytes = at_least_one(20);
    bench.runner.backend().unlaunched.set(Some(2));
    let built = bench.build("b1", source);
    let reason = built.evidence.reason.unwrap();
    assert!(
        reason.ends_with("its message was too long to keep"),
        "{reason}"
    );
    assert_eq!(built.evidence.launches[1].end, reason);
}

#[test]
fn cancellation_and_expiry_before_dispatch_launch_nothing() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("b1", SOURCE);
    let (launches, deadline) = (bench.launches(), bench.deadline);

    bench.cancel.store(true, Ordering::Relaxed);
    no_build(&bench.build("b2", SOURCE), Status::Cancelled, "cancelled");
    no_run(
        &bench.run("r1", &artifact, "{}"),
        Status::Cancelled,
        "cancelled",
    );
    bench.cancel.store(false, Ordering::Relaxed);

    bench.deadline = Instant::now();
    no_build(&bench.build("b3", SOURCE), Status::Timeout, "deadline");
    no_run(
        &bench.run("r2", &artifact, "{}"),
        Status::Timeout,
        "deadline",
    );
    bench.deadline = deadline;
    assert_eq!(bench.launches(), launches);

    // Neither refusal costs the next attempt anything.
    let ran = bench.run("r3", &artifact, "{}");
    assert_eq!(ending(&ran.record), super::CLEAN);
}

#[test]
fn unenforceable_limits_are_refused() {
    let mut bench = Bench::new(&[SOURCE]);
    let usual = bench.limits;
    let cases = [
        (
            "one process",
            Limits {
                processes: at_least_one(2),
                ..usual
            },
        ),
        (
            "whole MiB",
            Limits {
                memory_bytes: NonZeroU64::MIN,
                ..usual
            },
        ),
    ];

    let most = |value| NonZeroU64::new(value + 1).unwrap();
    let [wall_ms, cpu_ms, memory_bytes, scratch_bytes] = CEILINGS.map(|(_, value)| most(value));
    let ceilings = [
        ("wall time", Limits { wall_ms, ..usual }),
        ("CPU time", Limits { cpu_ms, ..usual }),
        (
            "memory limit",
            Limits {
                memory_bytes,
                ..usual
            },
        ),
        (
            "scratch",
            Limits {
                scratch_bytes,
                ..usual
            },
        ),
    ];

    for (reason, limits) in cases.into_iter().chain(ceilings) {
        bench.limits = limits;
        no_build(&bench.build(reason, SOURCE), Status::Unavailable, reason);
    }

    assert_eq!(bench.launches(), 0);
}

#[test]
fn an_attempt_id_yields_one_record_at_most() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("a1", SOURCE);
    bench.pins.policy = "earlier".into();
    let refused = bench.build("a2", SOURCE);
    assert_eq!(refused.record.attempt, "a2");
    bench.pins = bench.runner.installed();
    let launches = bench.launches();

    // Used by a build, used by a refusal, and never usable at all.
    for attempt in ["a1", "a2", "", &"a".repeat(129)] {
        let ran = bench.run_as(attempt, &artifact, "{}", |_| {});
        assert_eq!(ran.unwrap_err(), InvalidAttempt, "{attempt}");
    }

    assert_eq!(bench.launches(), launches);
}

#[test]
fn only_the_named_build_and_its_exact_bytes_can_run() {
    let other = "exit 3";
    let mut bench = Bench::new(&[SOURCE, other]);
    let first = bench.artifact("b1", SOURCE);
    let same = bench.artifact("b2", SOURCE);
    let second = bench.artifact("b3", other);
    let launches = bench.launches();

    // Identical bytes from another build are still another build.
    assert_eq!(first.sha256(), same.sha256());
    let ran = bench
        .run_as("r1", &same, "{}", |claims| claims.build = "b1".into())
        .unwrap();
    no_run(&ran, Status::Unavailable, "another build");
    let sha256 = first.sha256().into();
    let ran = bench.run_as("r2", &second, "{}", |claims| {
        claims.artifact_sha256 = sha256
    });
    let ran = ran.unwrap();
    no_run(&ran, Status::Unavailable, "another build");
    let ran = bench.run_as("r3", &first, "{}", |claims| {
        claims.input_sha256 = digest(b"[]")
    });
    let ran = ran.unwrap();
    no_run(&ran, Status::Unavailable, "input bytes do not match");

    let mut stranger = Bench::new(&[SOURCE]);
    let foreign = stranger.artifact("b1", SOURCE);
    let ran = bench.run("r4", &foreign, "{}");
    no_run(&ran, Status::Unavailable, "another runner");

    let path = first.path();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&path, "echo changed").unwrap();
    let ran = bench.run("r5", &first, "{}");
    no_run(&ran, Status::Unavailable, "artifact changed");
    fs::remove_file(&path).unwrap();
    let ran = bench.run("r6", &first, "{}");
    no_run(&ran, Status::Unavailable, "artifact changed");
    assert_eq!(bench.launches(), launches);
}
