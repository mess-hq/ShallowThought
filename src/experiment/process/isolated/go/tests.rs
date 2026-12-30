//! Portable counter doubles. No executable, filesystem toolchain or
//! guest is involved and these measurements cannot be installed.

use super::*;
use crate::experiment::controls::Request;

pub fn selection() -> Selection {
    Selection {
        candidate: Candidate {
            target: TARGET.into(),
            revision: "c".repeat(40),
            executable_sha256: digest(b"double"),
            kernel: "synthetic".into(),
            instance_sha256: digest(b"test-home"),
            toolchain: format!("{}+sha256.{}", policy::RELEASE, digest(b"test-inventory")),
            compiler_sha256: digest(b"double-compiler"),
            linker_sha256: digest(b"double-linker"),
            distribution_sha256: digest(b"synthetic-archive"),
            helpers_sha256: digest(b"synthetic-helpers"),
            imports_sha256: digest(b"double-archives"),
            policy: Policy::proposed(),
        },
        report_sha256: digest(b"simulated-boundary"),
    }
}

pub fn artifact() -> String {
    digest(b"one simulated artifact")
}

pub fn measured(request: Request<'_>, stdout: Vec<u8>) -> Row {
    let c = selection().candidate;
    let budget = c.policy.budget(request.artifact.is_none(), 0);
    let mut row = Row {
        attempt: request.attempt.into(),
        input_sha256: request.input_sha256.map(str::to_owned),
        applied: Some(c.policy.applied(&budget.limits)),
        no_children: true,
        leaf_removed: true,
        unmounted: true,
        tree_removed: true,
        ..Row::default()
    };

    let programs = if let Some(sha) = request.artifact {
        vec![("artifact", sha.to_owned(), None)]
    } else {
        vec![
            ("compile", c.compiler_sha256, Some(digest(b"archive"))),
            ("link", c.linker_sha256, Some(artifact())),
        ]
    };

    let mut before = Reading::default();

    for (i, (name, sha, product)) in programs.into_iter().enumerate() {
        let pid = 52 + i as i32;
        let step = row.stage(name, &sha, before.clone()).unwrap();
        let mut live = before.clone();
        let usage = &mut live.usage;
        usage.wall_us += 10;
        usage.members.push(pid);
        usage.tasks = 1;
        usage.peak_tasks = usage.peak_tasks.max(1);
        usage.populated = 1;
        step.left = Some(budget.balance(&live));
        step.released = Some(live);
        step.spawned = Some(pid);
        step.executed_sha256 = Some(sha);
        step.started = true;
        step.reaped = Some(Exit::Code(0));
        step.product = product.map(|sha256| Product {
            bytes: 2048,
            sha256,
        });
        step.capture = Some(Capture::Complete);
        before.usage.cpu_us += 100;
        before.usage.wall_us += 200;
        before.usage.peak_tasks = 4;
        before.usage.memory_peak = 8192;

        if step.product.is_some() {
            before.usage.scratch_used += 4096;
            before.logical += 2048;
        }

        step.after = Some(before.clone());
    }

    row.step().unwrap().stdout = stdout;
    row.final_reading = Some(before);
    row
}

#[test]
fn pending_link_and_artifact_use_the_verified_handoff_and_release() {
    let target = selection();
    let pins = target
        .pins(crate::experiment::execution::Mode::Simulated)
        .unwrap();
    let source = digest(b"source");
    let input = digest(b"input");
    let binary = artifact();
    let build = Request {
        attempt: "experiment-1",
        source_sha256: &source,
        input_sha256: None,
        artifact: None,
    };

    let trial = Request {
        attempt: "experiment-2",
        input_sha256: Some(&input),
        artifact: Some(&binary),
        ..build
    };

    for request in [build, trial] {
        let full = measured(request, vec![]);
        let check = |row: &Row| row.verify_progress(&target.candidate, &pins, request, WINDOW_MS);
        check(&full).unwrap();
        let mut row = full.clone();
        row.no_children = false;
        row.tree_removed = false;
        row.leaf_removed = false;
        row.unmounted = false;
        row.final_reading = None;
        row.step().unwrap().product = None;
        check(&row).unwrap();
        let step = row.step().unwrap();
        step.after = None;
        step.reaped = None;
        step.capture = None;
        check(&row).unwrap();
        assert!(full.extends(&row));

        let mut wrong = row.clone();
        wrong.step().unwrap().spawned = Some(8);
        assert!(check(&wrong).is_err());
        let mut wrong = row.clone();
        wrong.step().unwrap().left = None;
        assert!(check(&wrong).is_err());
        let mut wrong = row.clone();
        wrong.step().unwrap().staged_sha256 = source.clone();
        assert!(check(&wrong).is_err());
        let mut wrong = row.clone();
        wrong.step().unwrap().executed_sha256 = None;
        assert!(check(&wrong).is_err());
        let mut wrong = row.clone();

        if request.artifact.is_some() {
            wrong.input_sha256 = Some(source.clone());
        } else {
            wrong.step().unwrap().object_sha256 = Some(source.clone());
        }

        assert!(check(&wrong).is_err());

        let mut wrong = row.clone();
        wrong.step().unwrap().stdout.push(b'x');
        assert!(check(&wrong).is_err());
        let mut wrong = row.clone();
        wrong.intervention = full.final_reading.clone();
        assert!(check(&wrong).is_err());

        let step = row.step().unwrap();
        let at = step.released.clone().unwrap();
        row.output_request = Some(OutputRequest { at, sent: true });
        check(&row).unwrap();
        row.output_request.as_mut().unwrap().at.usage.wall_us = 0;
        assert!(check(&row).is_err());
    }
}

#[test]
fn suspend_and_clock_changes_cannot_extend_the_grant() {
    let origin = policy::Origin {
        issued_ms: 4000,
        issued_tick: 3000,
    };
    let whole = WINDOW_MS * 1000;
    assert_eq!(origin.at(4001, 3000 + whole).unwrap(), whole);
    assert_eq!(origin.at(4000 + WINDOW_MS, 3010).unwrap(), whole);
    assert!(origin.at(3999, 3010).is_err());
    assert!(origin.at(4001, 2999).is_err());
}

#[test]
fn two_scheduling_pauses_cannot_release_after_the_absolute_grant_deadline() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    let clock = Origin {
        issued_ms: 2000,
        issued_tick: 30,
    };
    let base = Instant::now();
    let phase = Cell::new(2_500_000);
    let (since, start, budget) = Policy::proposed()
        .begin_phase(
            false,
            3000,
            || Ok(phase.replace(2_600_000)),
            || base + Duration::from_micros(phase.get()),
        )
        .unwrap();
    assert_eq!(budget.wall_us, 500_000);
    let local = |us| (base + Duration::from_micros(since + us)).duration_since(start);

    let elapsed = |local, absolute: Option<u64>| {
        policy::phase_elapsed(local, Some((clock, since)), |origin| {
            origin.at(2000, origin.issued_tick + absolute.ok_or(Error::Lost)?)
        })
    };

    let mut sample = Reading::default();
    sample.usage.wall_us = elapsed(local(450_000), Some(since + 450_000))
        .unwrap()
        .as_micros() as u64;
    budget.check(None, Some(&sample), true, false).unwrap();
    // At +510 ms the local clock alone is still 90 ms short.
    assert_eq!(local(510_000), Duration::from_millis(410));

    for (at, grant, expected) in [
        (499_999, Some(since + 499_999), Ok(())),
        (500_000, Some(since + 500_000), Err(Stop::Wall)),
        (510_000, Some(since + 510_000), Err(Stop::Wall)),
        (600_000, Some(since + 490_000), Err(Stop::Wall)),
        (499_999, None, Err(Stop::Counters)),
        (499_999, Some(since - 1), Err(Stop::Counters)),
        (499_999, Some(since + 449_999), Err(Stop::Counters)),
    ] {
        let mut current = sample.clone();
        let mut sends = 0;
        let result = budget.reply(&mut current, elapsed(local(at), grant), |_| {
            sends += 1;
            Ok(())
        });
        assert_eq!(result, expected);
        assert_eq!(sends, usize::from(expected.is_ok()));

        if expected != Err(Stop::Counters) {
            assert_eq!(
                current.usage.wall_us,
                grant.unwrap().saturating_sub(since).max(at - 100_000)
            );
        }
    }
}

#[test]
fn a_watchdog_pause_between_counters_and_the_deadline_gate_keeps_the_actual_stop_time() {
    use std::time::Duration;

    let target = selection();
    let pins = target
        .pins(crate::experiment::execution::Mode::Simulated)
        .unwrap();
    let candidate = target.candidate;
    let budget = candidate.policy.budget(false, 0);
    let source = digest(b"source");
    let input = digest(b"input");
    let binary = artifact();
    let request = Request {
        attempt: "experiment-2",
        source_sha256: &source,
        input_sha256: Some(&input),
        artifact: Some(&binary),
    };
    let mut row = measured(request, vec![]);
    let step = row.step().unwrap();
    step.reaped = Some(Exit::Signal(9));
    let after = step.after.as_mut().unwrap();
    after.usage.wall_us = budget.wall_us + 9;
    let mut current = step.released.clone().unwrap();
    current.usage.wall_us = budget.wall_us - 5;
    let early = current.clone();
    row.final_reading = step.after.clone();
    let replay = |row: &Row| row.record(&candidate, &pins, request);
    assert!(budget.check(None, Some(&current), false, false).is_ok());
    budget
        .check_deadline(&mut current, Duration::from_micros(budget.wall_us - 1))
        .unwrap();
    assert_eq!(early, current);
    row.watchdog(Stop::Wall, Some(early.clone()), true);
    assert!(
        replay(&row).is_err(),
        "final exhaustion cannot justify an early stop"
    );

    // The surface was sampled 5 µs before the cutoff. The watchdog
    // is next scheduled 7 µs after it. Keep the actual overshoot.
    let at = budget.wall_us + 7;
    let stop = budget
        .check_deadline(&mut current, Duration::from_micros(at))
        .unwrap_err();
    assert_eq!(stop, Stop::Wall);
    row.watchdog(stop, Some(current.clone()), true);
    replay(&row).unwrap();
    let mut exact = early.clone();
    assert_eq!(
        budget.check_deadline(&mut exact, Duration::from_micros(budget.wall_us)),
        Err(Stop::Wall)
    );
    assert_eq!(exact.usage.wall_us, budget.wall_us);
    let mut expected = early;
    expected.usage.wall_us = at;
    assert_eq!(current, expected);
}

#[test]
fn a_shorter_grant_limits_each_tool_release_and_cold_replay() {
    let target = selection();
    let pins = target
        .pins(crate::experiment::execution::Mode::Simulated)
        .unwrap();
    let candidate = target.candidate;
    let policy = &candidate.policy;
    let source = digest(b"source");
    let request = Request {
        attempt: "experiment-build",
        source_sha256: &source,
        input_sha256: None,
        artifact: None,
    };
    let mut row = measured(request, Vec::new());
    row.since_us = 2_500_000;
    let budget = policy.budget_until(true, row.since_us, 3000).unwrap();
    assert_eq!(budget.wall_us, 500_000);
    assert!(policy.budget_until(false, 3_000_000, 3000).is_err());
    assert!(policy.budget_until(true, 0, WINDOW_MS + 1).is_err());
    assert!(row.record(&candidate, &pins, request).is_ok());
    assert!(row.record_until(&candidate, &pins, request, 3000).is_err());

    for step in &mut row.steps {
        step.left = Some(budget.balance(step.released.as_ref().unwrap()));
    }

    assert!(row.record_until(&candidate, &pins, request, 3000).is_ok());
    assert!(row.record(&candidate, &pins, request).is_err());
}
