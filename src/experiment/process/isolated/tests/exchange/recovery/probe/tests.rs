//! Deterministic inputs only. The counter examples have no route to a
//! host verdict, even a complete, correctly linked set of seven.

mod admission;
mod limits;
pub(super) mod progress;
mod receipts;

use super::*;
use Event::*;

pub(super) fn suitable() -> Readings {
    Readings {
        linux: true,
        cgroup_v2: true,
        read_only: Some(false),
        own_leaf: true,
        create_sibling: true,
        migrate: true,
        memory: true,
        cpu: true,
        pids: true,
        leaf_interfaces: true,
        memory_headroom: true,
        user_namespace: true,
        mount_namespace: true,
        tmpfs: true,
        subreaper_query: true,
        unshare: true,
        mount: true,
        umount: true,
    }
}

pub(super) fn plan(nonce: &[u8]) -> Plan {
    Plan {
        version: Version::V3,
        origin: Origin::Synthetic,
        observation_id: digest(nonce),
        build: Build {
            revision: "a".repeat(40),
            rustc: "rustc test".into(),
            executable_sha256: digest(b"test executable"),
        },
        kernel: "synthetic".into(),
        arch: "test".into(),
        policy: Policy::reviewed(),
        preflight: suitable(),
    }
}

pub(super) fn controls(case: Case) -> Applied {
    Applied {
        memory_max: case.limit(),
        swap_max: 0,
        pids_max: 4,
        cpu_max: "50000 100000".into(),
        tmpfs_bytes: SCRATCH,
        tmpfs_inodes: 8,
    }
}

pub(super) fn readings(group: i32) -> (Sample, Sample) {
    let before = Sample {
        wall_us: 50_000,
        cpu_us: 10_000,
        memory_peak: 10 << 20,
        memory_events_local: MemoryEvents::default(),
        scratch_used: SCRATCH / 2,
        populated: 1,
        members: vec![group],
        tasks: 2,
        peak_tasks: 2,
    };
    let after = Sample {
        wall_us: 80_000,
        cpu_us: 20_000,
        memory_peak: 20 << 20,
        scratch_used: SCRATCH,
        ..before.clone()
    };
    (before, after)
}

pub(super) fn memory_peaks(events: &mut [Event], after: u64, later: u64) {
    for event in events {
        match event {
            After(s) => s.memory_peak = after,
            Stop {
                sample: Some(s), ..
            }
            | Final(s) => s.memory_peak = later,
            _ => {}
        }
    }
}

fn intervention(case: Case, after: &Sample) -> (Event, Sample) {
    let mut end = Sample {
        cpu_us: 30_000,
        wall_us: 90_000,
        populated: 0,
        tasks: 0,
        members: vec![],
        ..after.clone()
    };

    let cause = match case {
        Case::Healthy => return (Finish, end),
        Case::Memory(_) => {
            end.memory_peak = LOWER;
            end.memory_events_local = MemoryEvents {
                max: 7,
                oom: 1,
                oom_kill: 1,
            };
            return (MemoryStep, end);
        }
        Case::Busy(_) => Cause::Cpu,
        Case::Idle(_) => Cause::Wall,
    };

    let (cpu_us, wall_us) = if cause == Cause::Cpu {
        (STOP_CPU, 500_000)
    } else {
        (25_000, STOP_WALL)
    };

    let stop = Sample {
        wall_us,
        cpu_us,
        ..after.clone()
    };
    end.cpu_us = cpu_us + 1_000;
    end.wall_us = wall_us + 10_000;
    (
        Stop {
            cause,
            sample: Some(stop),
            sent: true,
        },
        end,
    )
}

pub(super) fn events(ticket: &Ticket) -> Vec<Event> {
    // Deliberately reuse the PID, including across observations.
    let group = 41;
    let case = ticket.case;
    let healthy = case == Case::Healthy;
    let (before, after) = readings(group);
    let (step, end) = intervention(case, &after);
    let mut events = vec![
        Controls(controls(case)),
        Armed(Sample::default()),
        Dispatched,
        Spawned(group),
        Verified(group),
        Released,
        Checkpoint {
            started: case.started(),
        },
        Before(before),
        if healthy {
            OwnerClosedPipe
        } else {
            OwnerExited(Exit::Signal(9))
        },
        After(after),
        step,
        Reaped {
            group,
            exit: if healthy {
                Exit::Code(0)
            } else {
                Exit::Signal(9)
            },
        },
    ];

    let receipt = if healthy {
        events.push(OwnerExited(Exit::Code(0)));
        ReceiptState::Completed(Completion {
            ticket: ticket.clone(),
            group,
            exit_code: 0,
        })
    } else {
        ReceiptState::Absent
    };

    let journal = Journal {
        attempt_id: ticket.attempt_id.clone(),
        groups: case.started().then_some(group).into_iter().collect(),
        receipt,
        new_work_held: true,
    };
    events.extend([
        NoChildren,
        Final(end),
        Output {
            stdout_bytes: 192,
            stderr_bytes: 66,
        },
        Reopened(journal.clone()),
        Reopened(journal),
        GroupRemoved,
        TreeRemoved,
    ]);
    events
}

fn simulated(nonce: &[u8]) -> Report {
    simulated_plan(plan(nonce))
}

fn simulated_plan(plan: Plan) -> Report {
    let mut report = Report::new(plan);
    report.rechecked = Some(suitable());

    for ticket in &report.attempts {
        let mut row = Row::new(ticket.clone());

        for event in events(ticket) {
            row.record(event);
        }

        report.rows.push(row);
    }

    confirm(&mut report);
    report
}

fn confirm(report: &mut Report) {
    report.guard = GuardStatus::Stopped(Stage::AwaitingGuardExit);
    report.guard_exited(Some(0));
}

pub(super) fn reopen(report: &Report) -> io::Result<String> {
    let bytes = serde_json::to_vec_pretty(report).unwrap();
    replay(&bytes, &digest(&bytes))
}

// Rebuild even the internal event links for semantic tests. Only the
// decision about this ordered set of readings can reject the mutation.
pub(super) fn changed(plan: Plan, case: Case, edit: impl FnOnce(&mut Vec<Event>)) -> Report {
    let mut report = simulated_plan(plan);
    let row = report
        .rows
        .iter_mut()
        .find(|r| r.ticket.case == case)
        .unwrap();
    let mut changed = events(&row.ticket);
    edit(&mut changed);
    row.events.clear();

    for event in changed {
        row.record(event);
    }

    confirm(&mut report);
    report
}

#[track_caller]
fn reject(case: Case, edit: impl FnOnce(&mut Vec<Event>)) {
    let report = changed(plan(b"counter regression"), case, edit);
    let row = report.rows.iter().find(|r| r.ticket.case == case).unwrap();
    let reason = row
        .check(report.validate().unwrap())
        .expect_err("mutated row must fail");
    assert_outcome(&report, case, Some(reason));
}

#[track_caller]
pub(super) fn assert_outcome(report: &Report, case: Case, expected: Option<Problem>) -> String {
    let version = report.validate().unwrap();
    let row = report.rows.iter().find(|r| r.ticket.case == case).unwrap();
    assert_eq!(row.check(version).err(), expected, "{case:?}");
    assert_eq!(report.complete(), expected.is_none(), "{case:?}");
    let screen = reopen(report).unwrap();
    let outcome = expected.map_or_else(|| "within bounds".into(), |reason| reason.to_string());
    let prefix = &row.ticket.attempt_id[..12];
    assert!(
        screen.contains(&format!("{case:?} · {prefix} · {outcome}\n")),
        "{screen}"
    );
    assert!(screen.contains("SYNTHETIC") && screen.contains("HOLD · unverified"));
    assert!(!screen.contains("DEMONSTRATED"));
    screen
}
