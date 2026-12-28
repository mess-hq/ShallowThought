//! Enter a separate process for PR_SET_CHILD_SUBREAPER and wait(-1).
//! The writer, child, sockets, exits and SQLite checkpoints are real.
//! No cgroup, mount, namespace or pressure fixture is used.

mod durability;
mod persistence;
mod series;

use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use rustix::process::{Pid, getpgid};

use super::super::tests as examples;
use super::*;

const DOUBLE_GUARD: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::linux::tests::double_guard";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Read(Point),
    AfterPeak(u64),
    FailedControl,
}

struct Double<'a> {
    dir: &'a Path,
    group: AtomicI32,
    fail: Option<Fault>,
    sampling: Option<&'a (dyn Fn(Point) + Sync)>,
    kill: File,
}

impl Surface for Double<'_> {
    fn verify(&self, group: i32, _: Case) -> io::Result<()> {
        let pid = Pid::from_raw(group).unwrap();
        assert_eq!(getpgid(Some(pid))?, pid);

        // The second membership check precedes the memory step. By then
        // the dead writer's lock must be gone, but its durable hold remains.
        if self.group.swap(group, Ordering::AcqRel) == 0 {
            assert!(matches!(Snapshot::inspect(self.dir), Err(Error::Held)));
        } else {
            let saved = Snapshot::inspect(self.dir).unwrap();
            let current = saved.current().unwrap();
            assert!(current.held() && current.probe.is_none() && current.records.is_empty());
        }

        Ok(())
    }

    fn sample(&self, _: Instant, point: Point) -> io::Result<Sample> {
        // Synchronous requests are the barriers. The selected read cannot
        // occur before or after the named transition, even on a busy host.
        if self.fail == Some(Fault::Read(point)) {
            return Err(io::Error::other("injected read failure"));
        }

        if let Some(sampling) = self.sampling {
            sampling(point);
        }

        let group = self.group.load(Ordering::Acquire);
        let (before, mut after) = examples::readings(group);

        if let Some(Fault::AfterPeak(peak)) = self.fail {
            after.memory_peak = peak;
        }

        match point {
            Point::Arm | Point::Admission | Point::Poll => Ok(Sample::default()),
            Point::Release | Point::Released | Point::Before => Ok(before),
            Point::After | Point::Advance => Ok(after),
            Point::Final => Ok(Sample {
                cpu_us: 30_000,
                wall_us: 90_000,
                tasks: 0,
                populated: 0,
                members: vec![],
                ..after
            }),
        }
    }

    // All time readings in this double are injected. Scheduling delays
    // must not replace a requested barrier failure with a real wall stop.
    fn elapsed(&self, _: Instant) -> Duration {
        Duration::ZERO
    }

    fn stop(&self) -> bool {
        boundary::kill(&self.kill)
    }
}

#[test]
fn real_healthy_control_and_both_owner_loss_barriers() {
    dedicated("checkpoints");
}

#[test]
fn sampling_failure_excludes_admission_release_or_continued_work() {
    dedicated("watchdog");
}

fn dedicated(scenario: &str) {
    let root = tempfile::tempdir().unwrap();
    let child = Command::new("/proc/self/exe")
        .args(["--exact", DOUBLE_GUARD, "--ignored", "--nocapture"])
        .env_clear()
        .env("LOSS_REGRESSION", scenario)
        .env("TMPDIR", root.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
#[ignore = "dedicated subreaper for pipe doubles only"]
fn double_guard() {
    let Ok(scenario) = std::env::var("LOSS_REGRESSION") else {
        return;
    };
    set_child_subreaper(Some(getpid())).unwrap();
    assert!(child_subreaper().unwrap().is_some());

    match scenario.as_str() {
        "watchdog" => {
            for (point, spawns, releases) in [
                (Point::Arm, 0, 0),
                (Point::Admission, 0, 0),
                (Point::Release, 1, 0),
                (Point::Released, 1, 1),
            ] {
                failure(point, spawns, releases);
            }
        }
        "dispatch" => persistence::exercise(Case::Healthy, Point::Admission),
        "release" => persistence::exercise(Case::Healthy, Point::Release),
        "advance" => persistence::exercise(Case::Memory(Side::Before), Point::Advance),
        "finish" => persistence::exercise(Case::Healthy, Point::Advance),
        "output" => durability::exercise(Stage::Output),
        "progress" => durability::exercise(Stage::Evidence),
        "confirmed" => durability::exercise(Stage::InterruptedGuard),
        "survivor" => series::survival(),
        "after-limit" => series::live_after_limit(),
        "checkpoints" => {
            normal();
            failed_control(Fault::FailedControl, Stage::Control);
            failed_control(Fault::Read(Point::After), Stage::Survivor);

            for side in [Side::Before, Side::After] {
                loss(side);
                memory(side);
            }
        }
        _ => unreachable!(),
    }
}

fn exercise(case: Case, fail: Option<Fault>) -> (Row, Observed) {
    let ticket = examples::plan(b"pipe")
        .tickets()
        .into_iter()
        .find(|t| t.case == case)
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();

    if fail == Some(Fault::FailedControl) {
        fs::File::create_new(dir.join("fail-control")).unwrap();
    }

    let control = dir.join("cgroup.kill");
    let original = dir.join("original");
    let surface = Double {
        dir,
        group: AtomicI32::new(0),
        fail,
        sampling: None,
        kill: File::create_new(&control).unwrap(),
    };
    fs::rename(&control, &original).unwrap();
    fs::write(&control, "replacement").unwrap();

    let (log, records) = Log::channel();
    log.record(Event::Controls(examples::controls(case)));
    let result = measure::run(&surface, dir, None, &ticket, &log, process::Owner::output);
    let mut row = Row::new(ticket);
    drop(surface);
    drop(log);

    for update in records {
        row.record(update.resolve(false).unwrap());
    }

    let seen = |test: fn(&Event) -> bool| row.events.iter().any(|e| test(&e.event));
    assert_eq!(
        dir.join("spawned").exists(),
        seen(|e| matches!(e, Event::Spawned(_)))
    );
    assert_eq!(
        dir.join("released").exists(),
        seen(|e| matches!(e, Event::Released))
    );
    assert_eq!(
        dir.join("memory").exists(),
        seen(|e| matches!(e, Event::MemoryStep))
    );
    assert!(seen(|e| *e == Event::NoChildren));
    assert!(seen(|e| matches!(e, Event::Final(s) if s.empty())));
    assert_eq!(fs::read(&control).unwrap(), b"replacement");
    let stopped = fs::read(&original).unwrap();
    assert_eq!(stopped, if fail.is_some() { vec![b'1'] } else { vec![] });
    fs::remove_file(original).unwrap();
    row.record(Event::GroupRemoved);
    let path = dir.to_owned();
    root.close().unwrap();
    assert!(!path.exists());
    row.record(Event::TreeRemoved);
    (row, result)
}

fn failure(point: Point, spawns: usize, releases: usize) {
    let (row, result) = exercise(Case::Healthy, Some(Fault::Read(point)));
    assert_eq!(result, Err(Stage::Watchdog));
    let facts: Vec<_> = row.events.iter().map(|e| &e.event).collect();
    let count = |test: fn(&Event) -> bool| facts.iter().filter(|e| test(e)).count();
    assert_eq!(
        count(|e| matches!(e, Event::Armed(_))),
        usize::from(point != Point::Arm)
    );
    assert_eq!(count(|e| matches!(e, Event::Dispatched)), spawns);
    assert_eq!(count(|e| matches!(e, Event::Spawned(_))), spawns);
    assert_eq!(count(|e| matches!(e, Event::Verified(_))), spawns);
    assert_eq!(count(|e| matches!(e, Event::Released)), releases);
    assert_eq!(
        count(|e| matches!(e, Event::Reopened(j) if j.new_work_held
        && j.groups.is_empty() && j.receipt == ReceiptState::Absent)),
        spawns * 2
    );
    assert_eq!(count(|e| matches!(e, Event::Reaped { .. })), spawns);
    assert_eq!(
        count(|e| matches!(
            e,
            Event::Stop {
                cause: Cause::ReadFailed,
                sent: true,
                ..
            }
        )),
        1
    );
    assert!(matches!(
        facts.as_slice(),
        [.., Event::GroupRemoved, Event::TreeRemoved]
    ));

    if let Some(Event::Spawned(pid)) = facts.iter().find(|e| matches!(e, Event::Spawned(_))) {
        assert!(
            facts
                .iter()
                .any(|e| matches!(e, Event::Reaped { group, .. } if group == pid))
        );
    }

    let mut report = Report::new(examples::plan(b"pipe"));
    report.rechecked = Some(examples::suitable());
    report.guard = GuardStatus::Stopped(result.unwrap_err());
    report.rows.push(row);
    let screen = examples::reopen(&report).unwrap();
    assert!(screen.contains("HOLD · unverified") && !screen.contains("DEMONSTRATED"));
    assert!(screen.contains(&format!("{spawns} workload launches · {releases} releases")));
}

fn normal() {
    let (row, result) = exercise(Case::Healthy, None);
    assert_eq!(result, Ok(()));
    assert_eq!(row.check(Version::V3), Ok(()), "{row:#?}");
}

fn failed_control(fault: Fault, expected: Stage) {
    let (row, result) = exercise(Case::Healthy, Some(fault));
    assert_eq!(result, Err(expected));
    assert!(row.check(Version::V3).is_err());
    let facts: Vec<_> = row.events.iter().map(|e| &e.event).collect();
    assert!(facts.iter().any(|e| matches!(
        e, Event::Reaped { exit: Exit::Code(code), .. } if *code != 0
    )));
    assert_eq!(
        facts
            .iter()
            .filter(|e| matches!(
                e, Event::Reopened(journal) if journal.receipt == ReceiptState::Absent
                    && journal.new_work_held
            ))
            .count(),
        2
    );
}

fn loss(side: Side) {
    let (row, result) = exercise(Case::Idle(side), None);
    assert_eq!(result, Ok(()));
    let facts: Vec<_> = row.events.iter().map(|e| &e.event).collect();
    let [
        ..,
        Event::OwnerExited(Exit::Signal(libc::SIGKILL)),
        Event::After(_),
        Event::Reaped {
            group,
            exit: Exit::Code(0),
        },
        Event::NoChildren,
        Event::Final(_),
        Event::Output {
            stderr_bytes: 66, ..
        },
        Event::Reopened(first),
        Event::Reopened(second),
        Event::GroupRemoved,
        Event::TreeRemoved,
    ] = facts.as_slice()
    else {
        panic!("unverified child after owner loss: {row:#?}");
    };
    assert!(facts.contains(&&Event::Spawned(*group)));
    assert_eq!(first, second);
    assert_eq!(first.receipt, ReceiptState::Absent);
    assert!(first.new_work_held);
    assert_eq!(
        first.groups,
        if side == Side::After {
            vec![*group]
        } else {
            vec![]
        }
    );
    assert!(
        row.check(Version::V3).is_err(),
        "no resource intervention in a pipe test"
    );
}

fn memory(side: Side) {
    let case = Case::Memory(side);
    let (row, result) = exercise(case, None);
    assert_eq!(result, Ok(()));
    let facts: Vec<_> = row.events.iter().map(|e| &e.event).collect();
    assert!(facts.windows(3).any(|set| matches!(
        set,
        [
            Event::OwnerExited(Exit::Signal(libc::SIGKILL)),
            Event::After(_),
            Event::MemoryStep
        ]
    )));
    assert!(
        row.check(Version::V3).is_err(),
        "a pipe double cannot prove an OOM"
    );
    let (failed, outcome) = exercise(case, Some(Fault::Read(Point::After)));
    assert_eq!(outcome, Err(Stage::Survivor));
    assert!(!failed.events.iter().any(|e| e.event == Event::MemoryStep));
}
