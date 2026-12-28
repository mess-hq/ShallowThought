//! Exercise the guard's real first-failure decision, persistence and replay
//! with injected rows or a pipe-only stand-in at the selected checkpoint.

use std::sync::Mutex;

use super::*;
use Event::*;

#[test]
fn only_new_v3_plans_can_dispatch() {
    let mut plan = examples::plan(b"admission");
    let build = plan.build.clone();
    assert!(!admitted(&plan, &build));
    plan.origin = Origin::Linux;
    assert!(admitted(&plan, &build));
    plan.build.revision = "b".repeat(40);
    assert!(!admitted(&plan, &build));
    plan.build = build.clone();
    plan.version = Version::V2;
    assert!(!admitted(&plan, &build));

    let mut replay_only = examples::plan(b"series");
    replay_only.version = Version::V2;
    let old = Report::new(replay_only);
    let mut mixed = old.clone();
    mixed.plan.version = Version::V3;
    let mut partial = Report::new(examples::plan(b"interrupted"));
    partial.rows.push(Row::new(partial.attempts[0].clone()));

    for mut report in [old, mixed, partial] {
        report.rechecked = Some(examples::suitable());
        assert_eq!(
            progress::series(
                &mut report,
                |_| panic!("unexpected save"),
                |_, _| panic!("dispatch")
            ),
            Err(Stage::Evidence)
        );
    }
}

#[test]
fn case_two_continues_only_with_a_live_cpu_crossing() {
    let case = Case::Busy(Side::Before);

    for failure in [None, Some((Stage::Evidence, Problem::CpuProgress))] {
        run(case, failure, |ticket, log| {
            let mut events = examples::events(ticket);
            examples::progress::busy(&mut events, 2_140);

            if failure.is_some() {
                let Stop {
                    sample: Some(stop), ..
                } = &mut events[10]
                else {
                    unreachable!()
                };
                stop.cpu_us = STOP_CPU - 1;
            }

            for event in events {
                log.record(event);
            }

            Ok(())
        });
    }
}

#[test]
fn case_two_can_reach_the_memory_limit_only_after_survival() {
    let case = Case::Busy(Side::Before);
    let limit = case.limit();
    let rejected = Some((Stage::Evidence, Problem::AfterMemory));

    for (peak, failure) in [(limit - 4096, None), (limit, rejected)] {
        let report = run(case, failure, |ticket, log| {
            let mut events = examples::events(ticket);
            examples::memory_peaks(&mut events, peak, limit);

            for event in events {
                log.record(event);
            }

            Ok(())
        });

        if failure.is_some() {
            assert_eq!(report.rows.len(), 2);
            assert_eq!(report.rows[0].check(Version::V3), Ok(()));
            assert!(
                examples::reopen(&report)
                    .unwrap()
                    .contains("Stopped at Evidence")
            );
        }
    }
}

#[test]
fn a_failed_witness_or_outcome_preserves_the_prefix_and_blocks_dispatch() {
    for case in CASES {
        rejected(case, Problem::SurvivalSequence, |e| e.swap(8, 9));
        rejected(case, Problem::History, |events| {
            let [.., Reopened(last), GroupRemoved, TreeRemoved] = events.as_mut_slice() else {
                unreachable!()
            };
            last.new_work_held = false;
        });
        rejected(case, Problem::Cleanup, |e| {
            assert_eq!(e.pop(), Some(TreeRemoved));
        });
        rejected(case, Problem::Ceiling, |events| {
            for event in events {
                if let Final(s) = event {
                    s.cpu_us = CPU_US + 1;
                }
            }
        });
    }

    rejected(Case::Healthy, Problem::History, |events| {
        for event in events {
            if let Reopened(j) = event {
                j.receipt = ReceiptState::Absent;
            }
        }
    });

    for side in [Side::Before, Side::After] {
        let memory = Case::Memory(side);
        rejected(memory, Problem::Pressure, |e| {
            let After(after) = &mut e[9] else {
                unreachable!()
            };
            after.memory_events_local.oom = 1;
        });
        rejected(memory, Problem::Intervention, |e| {
            e[10] = Stop {
                cause: Cause::Wall,
                sent: true,
                sample: None,
            };
        });
        rejected(Case::Idle(side), Problem::CpuProgress, |e| {
            let After(after) = &mut e[9] else {
                unreachable!()
            };
            after.cpu_us = 10_000;
            let Stop {
                sample: Some(stop), ..
            } = &mut e[10]
            else {
                unreachable!()
            };
            stop.cpu_us = 10_000;
        });
    }
}

fn rejected(case: Case, reason: Problem, edit: impl FnOnce(&mut Vec<Event>)) {
    // First isolate the row from guard-exit and series-length refusals.
    let full = examples::changed(examples::plan(b"series"), case, edit);
    examples::assert_outcome(&full, case, Some(reason));
    run(case, Some((Stage::Evidence, reason)), |ticket, log| {
        let row = full.rows.iter().find(|r| &r.ticket == ticket).unwrap();

        for entry in &row.events {
            log.record(entry.event.clone());
        }

        Ok(())
    });
}

#[test]
fn the_live_guard_stops_at_survivor_when_after_reaches_the_limit() {
    dedicated("after-limit");
}

pub(super) fn live_after_limit() {
    for case in CASES {
        let (row, result) = exercise(case, Some(Fault::AfterPeak(case.limit())));
        assert_eq!(result, Err(Stage::Survivor), "{case:?}");
        assert!(row.events.iter().any(|entry| matches!(
            &entry.event, After(s) if s.memory_peak == case.limit()
        )));
        assert!(
            !row.events
                .iter()
                .any(|e| matches!(e.event, Finish | MemoryStep))
        );
    }
}

#[test]
fn only_the_exact_survival_reply_can_precede_the_after_sample() {
    dedicated("survivor");
}

pub(super) fn survival() {
    for case in CASES {
        for marker in [Some("missing-reply"), Some("wrong-reply"), None] {
            failed_survival(case, marker);
        }
    }
}

fn failed_survival(case: Case, marker: Option<&str>) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();

    if let Some(name) = marker {
        File::create_new(dir.join(name)).unwrap();
    }

    let failure = Some((Stage::Survivor, Problem::SurvivalSequence));
    let report = run(case, failure, |ticket, log| {
        let check = |point| {
            assert!(
                marker.is_none() || point != Point::After,
                "sampled without S"
            )
        };

        let surface = Double {
            dir,
            group: AtomicI32::new(0),
            fail: marker.is_none().then_some(Fault::Read(Point::After)),
            sampling: Some(&check),
            kill: File::create_new(dir.join("stop")).unwrap(),
        };
        log.record(Controls(examples::controls(case)));
        measure::run(&surface, dir, None, ticket, log, process::Owner::output)
    });
    let events = &report.rows.last().unwrap().events;
    assert!(events.iter().any(|e| matches!(e.event, Before(_))));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e.event, After(_) | Finish | MemoryStep))
    );
    assert!(events.iter().any(|e| e.event == NoChildren));
    assert_eq!(fs::read(dir.join("stop")).unwrap(), b"1");
    assert!(!dir.join("memory").exists());
    assert!(examples::reopen(&report).unwrap().contains("After missing"));
}

fn run(
    case: Case,
    failure: Option<(Stage, Problem)>,
    inject: impl Fn(&Ticket, &Log) -> Observed + Sync,
) -> Report {
    let mut report = Report::new(examples::plan(b"series"));
    report.rechecked = Some(examples::suitable());
    let mut saved = None;
    let dispatched = Mutex::new(Vec::new());
    let result = progress::series(
        &mut report,
        |r| {
            saved = Some(r.clone());
            Ok(())
        },
        |ticket, log| {
            dispatched.lock().unwrap().push(ticket.case);

            if ticket.case == case {
                return inject(ticket, log);
            }

            for event in examples::events(ticket) {
                log.record(event);
            }

            Ok(())
        },
    );
    let saved = saved.unwrap();
    assert_eq!(dispatched.into_inner().unwrap(), CASES[..saved.rows.len()]);
    assert_eq!(
        serde_json::to_vec(&saved).unwrap(),
        serde_json::to_vec(&report).unwrap()
    );
    assert!(!saved.complete());
    let screen = examples::reopen(&saved).unwrap();
    assert!(screen.contains("SYNTHETIC") && screen.contains("HOLD · unverified"));

    if let Some((stage, _)) = failure {
        assert_eq!(result, Err(stage));
        assert_eq!(report.rows.last().unwrap().ticket.case, case);
        report.guard = GuardStatus::Stopped(stage);
    } else {
        assert_eq!(result, Ok(()));
        assert_eq!(report.rows.len(), CASES.len());
        report.guard = GuardStatus::Stopped(Stage::AwaitingGuardExit);
    }

    report.guard_exited(Some(0));
    examples::assert_outcome(&report, case, failure.map(|(_, reason)| reason));
    report
}
