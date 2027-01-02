//! Exercise the same stop check as private spawn and every monitor poll.
//! The clock advances during staging or supervision. No process is started.

use super::*;

#[test]
fn a_regressed_clock_expires_the_grant_without_inventing_elapsed_time() {
    for before_first in [true, false] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        home.signals.ms.store(50, Ordering::SeqCst);
        let consent = grant(&home).unwrap();
        let signals = Signals::default();
        signals.ms.store(50, Ordering::SeqCst);
        let job =
            experiment::Job::claim(
                &lock,
                consent,
                "test",
                setup(),
                signals,
                |_| Ok(selection()),
            )
            .unwrap();
        let regress = |_: usize, _: &mut Value| job.clock().store(49, Ordering::SeqCst);

        if before_first {
            job.clock().store(49, Ordering::SeqCst);
        }

        let scans = Scans {
            change: Some(&regress),
            ..Default::default()
        };
        let mut guard = Guard::default();
        job.execute(&scans, &mut guard).unwrap();
        assert_eq!(scans.calls.get(), usize::from(!before_first));
        assert_eq!((guard.calls, guard.closes), (0, 0));
        let status = check_blocked_status(&lab.home, &lab.proposal, "stopped");
        let result = questions::verified(lab);
        assert_eq!(result["verification"], "verified");
        assert_eq!(result["execution"], "stopped");
        assert_eq!(result["outcome"], "unavailable");
        assert_eq!(result["stop_reason"], "deadline_expired");
        assert!(result["recommendation"].is_null());

        for progress in [&status["comparison"]["progress"], &result["progress"]] {
            assert_eq!(progress["elapsed_us"], Value::Null);
            assert_eq!(progress["remaining_us"], 0);
        }

        let report = lab
            .read()
            .verify_experiment(&lab.home, result["evidence_sha256"].as_str().unwrap());
        assert!(report.contains("elapsed since preview unknown"), "{report}");
        assert!(!report.contains(&u64::MAX.to_string()));
    }
}

struct Pause<'a> {
    ms: &'a AtomicU64,
    started: bool,
}

impl Collect for Pause<'_> {
    fn scan(&self, _: &[u8], local: Local<'_>) -> Scan {
        assert_eq!(local.stop(), None);
        assert!(setup().scan_ms < setup().total_ms);
        self.ms.store(setup().scan_ms, Ordering::SeqCst);
        let status = local.stop();
        assert_eq!(status, Some(Status::Timeout));
        let timeout = status.unwrap();

        if self.started {
            Scan::Settled(Capture {
                status: timeout,
                stdout: b"partial".to_vec(),
                stderr: Vec::new(),
            })
        } else {
            Scan::Unstarted(timeout)
        }
    }
}

fn cpu_then_wall(row: &mut go::Row, justified: bool) {
    if row.input_sha256.is_none() {
        return;
    }

    let policy = selection().candidate.policy;
    let budget = policy
        .budget_until(false, row.since_us, setup().total_ms)
        .unwrap();
    assert_eq!(budget.wall_us, 550_000);
    let step = row.step().unwrap();
    let mut trip = step.released.clone().unwrap();
    step.left = Some(budget.balance(&trip));
    step.stdout.clear();
    step.reaped = Some(go::Exit::Signal(9));
    trip.usage.wall_us = 520_000;
    trip.usage.cpu_us = if justified { 500_000 } else { 499_999 };
    let after = step.after.as_mut().unwrap();
    after.usage.wall_us = 540_000;
    after.usage.cpu_us = 500_020;
    let mut last = after.clone();
    last.usage.wall_us = 570_000;
    row.watchdog(go::Stop::Cpu, Some(trip), true);
    row.finish_stop(budget, &last, true);
    assert_eq!(row.stop, Some(go::Stop::Wall));
    row.final_reading = Some(last);
}

#[test]
fn cleanup_crossing_the_wall_limit_preserves_the_earlier_cpu_intervention() {
    for justified in [true, false] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let mut guard = Guard {
            clock: Some(job.clock()),
            id: consent.id().into(),
            timing: Some(&|phase| if phase == 1 { (1, 2) } else { (89_450, 90_020) }),
            observe: Some(&|row| cpu_then_wall(row, justified)),
            ..Default::default()
        };
        let result = job.execute(&Scans::default(), &mut guard);
        let report = lab.read().experiment_evidence(&lab.home, false);
        assert_eq!(
            slot_free(&lab.db()).is_ok(),
            justified,
            "{result:?} {report}"
        );
        assert_eq!((guard.calls, guard.closes), (2, 1));
        assert!(!report.contains("Verified observations"));
        assert_eq!(report.contains("HOLD"), !justified);

        if justified {
            for fact in [
                "watchdog Cpu at 520000 µs",
                "final Wall at 570000 µs",
                "Timeout",
                "late receipt",
                "cleanup confirmed",
            ] {
                assert!(report.contains(fact), "{fact} missing in {report}");
            }
        } else {
            assert!(report.contains("Rejected guard evidence"), "{report}");
        }

        let copy = proof::copy(&home);
        let read = Review::load(copy.path(), &lab.proposal).unwrap();
        assert_eq!(report, read.experiment_evidence(copy.path(), false));
        assert!(claim_experiment(&lock, consent).is_err());
    }
}

#[test]
fn scan_clock_limits_staging_and_supervision_inside_a_longer_grant() {
    let (home, lock) = reviewed();
    let lab = &home.lab;

    for started in [false, true] {
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let pause = Pause {
            ms: job.clock(),
            started,
        };
        let mut guard = Guard::default();
        job.execute(&pause, &mut guard).unwrap();
        assert_eq!(guard.calls, 0);
        assert!(idle(&lab.db()).unwrap());
        assert!(claim_experiment(&lock, consent).is_err());
        let report = lab.read().experiment_evidence(&lab.home, false);
        let last = report.rsplit("SYNTHETIC · ").next().unwrap();
        assert!(
            last.contains("timeout") && !last.contains("Expired"),
            "{last}"
        );
        assert!(last.contains(if started {
            "1/4 confirmed"
        } else {
            "0/4 confirmed"
        }));
        assert!(last.contains(if started { "stdout 7 B" } else { "stdout 0 B" }));
        assert!(!last.contains("Verified observations") && !last.contains("HOLD"));
    }
}

#[test]
fn a_pause_when_the_owner_starts_cannot_predate_a_real_trial() {
    use crate::experiment::process::sample_time;
    use std::time::{Duration, Instant};

    // The same 20 ms interruption between the two owner samples used to
    // shift a +1000 ms intent past a real +1005 ms guard checkpoint.
    let base = Instant::now();
    let instant = |ms| base + Duration::from_millis(ms);
    let time = Cell::new(10);
    let sample = || time.replace(30);
    let (wall, start) = sample_time(sample, || instant(sample()));
    let owner = |ms: u64| ms.max(wall + instant(ms).duration_since(start).as_millis() as u64);

    for trial_ms in [1005, 999] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        job.clock().store(owner(100), Ordering::SeqCst);

        let timing = |phase| {
            if phase == 1 {
                (150, owner(1000))
            } else {
                (trial_ms, owner(1006))
            }
        };

        let mut guard = Guard {
            id: consent.id().into(),
            clock: Some(job.clock()),
            timing: Some(&timing),
            ..Default::default()
        };
        let result = job.execute(&Scans::default(), &mut guard);
        assert_eq!((guard.calls, guard.closes), (2, 1));
        let genuine = trial_ms == 1005;
        assert_eq!(result.is_ok(), genuine, "{result:?}");
        assert_eq!(slot_free(&lab.db()).is_ok(), genuine);
        assert!(claim_experiment(&lock, consent).is_err());
        let report = lab.read().experiment_evidence(&lab.home, false);
        let copy = proof::copy(&home);
        let saved = Review::load(copy.path(), lab.read().id()).unwrap();
        assert_eq!(saved.experiment_evidence(copy.path(), false), report);
        assert_eq!(
            report.contains("Verified observations"),
            genuine,
            "{report}"
        );
        assert_eq!(
            report.contains("Rejected guard evidence"),
            !genuine,
            "{report}"
        );
    }
}
