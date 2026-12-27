//! Publish a persistence failure *during* a valid sample. The timer must
//! deny the selected command even though its own counters still look good.

use std::sync::mpsc;

use super::*;

#[test]
fn failed_save_during_dispatch() {
    dedicated("dispatch");
}

#[test]
fn failed_save_during_release() {
    dedicated("release");
}

#[test]
fn failed_save_during_memory_advance() {
    dedicated("advance");
}

#[test]
fn failed_save_during_healthy_finish() {
    dedicated("finish");
}

pub(super) fn exercise(case: Case, gate: Point) {
    let mut report = Report::new(examples::plan(b"in-flight"));
    report.rechecked = Some(examples::suitable());
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let (pause, sampling) = mpsc::channel();
    let result = progress::series(
        &mut report,
        |r| {
            let row = r.rows.last().unwrap();
            let last = row.events.last().map(|entry| &entry.event);

            if row.ticket.case == case && pending(gate, last) {
                sampling.recv_timeout(Duration::from_secs(10)).unwrap();
                return Err(io::Error::other("injected persistence failure"));
            }

            Ok(())
        },
        |ticket, log| {
            // Reach the memory ticket without running earlier workloads.
            if ticket.case != case {
                for event in examples::events(ticket) {
                    log.record(event);
                }

                return Ok(());
            }

            let interrupt = |point| {
                if gate == point {
                    pause.send(()).unwrap();
                    // Only the injected sampler waits on this barrier. Its
                    // next read is valid but the writer has already failed.
                    assert_eq!(log.confirm_saved(), Err(Stage::Evidence));
                }
            };

            let surface = Double {
                dir,
                group: AtomicI32::new(0),
                fail: None,
                sampling: Some(&interrupt),
                kill: File::create_new(dir.join("stop")).unwrap(),
            };
            log.record(Event::Controls(examples::controls(case)));
            let observed = measure::run(&surface, dir, None, ticket, log, process::Owner::output);
            finish(observed, log, |_| panic!("journal still needed"))
        },
    );

    assert_eq!(result, Err(Stage::Evidence));
    report.guard = GuardStatus::Stopped(Stage::Evidence);
    let row = report.rows.last().unwrap();
    assert_eq!(row.ticket.case, case);
    verify(dir, row, gate);
    assert!(
        examples::reopen(&report)
            .unwrap()
            .contains("HOLD · unverified")
    );
}

fn pending(point: Point, last: Option<&Event>) -> bool {
    matches!(
        (point, last),
        (Point::Admission, Some(Event::Armed(_)))
            | (Point::Release, Some(Event::Verified(_)))
            | (Point::Advance, Some(Event::After(_)))
    )
}

fn verify(dir: &Path, row: &Row, gate: Point) {
    let spawned = gate != Point::Admission;
    let released = gate == Point::Advance;
    let count =
        |predicate: fn(&Event) -> bool| row.events.iter().filter(|e| predicate(&e.event)).count();
    assert_eq!(count(|e| *e == Event::Dispatched), usize::from(spawned));
    assert_eq!(
        count(|e| matches!(e, Event::Spawned(_))),
        usize::from(spawned)
    );
    assert_eq!(count(|e| *e == Event::Released), usize::from(released));
    assert_eq!(count(|e| matches!(e, Event::Finish | Event::MemoryStep)), 0);
    assert_eq!(
        count(|e| matches!(e, Event::Reaped { .. })),
        usize::from(spawned)
    );

    if row.ticket.case == Case::Healthy && gate == Point::Advance {
        let facts: Vec<_> = row.events.iter().map(|entry| &entry.event).collect();
        assert!(facts.windows(2).any(|pair| matches!(
            pair,
            [Event::Reaped { exit: Exit::Code(child), .. }, Event::OwnerExited(Exit::Code(owner))]
                if *child != 0 && *owner != 0
        )));
    }

    assert_eq!(count(|e| *e == Event::NoChildren), 1);
    assert_eq!(
        count(|e| matches!(
            e,
            Event::Stop {
                cause: Cause::Cancelled,
                sent: true,
                ..
            }
        )),
        1
    );
    assert_eq!(fs::read(dir.join("stop")).unwrap(), b"1");
    assert_eq!(dir.join("spawned").exists(), spawned);
    assert_eq!(dir.join("released").exists(), released);
    assert!(!dir.join("memory").exists());

    let saved = Snapshot::inspect(dir).unwrap();
    assert!(!saved.damaged);
    assert_eq!(saved.current().is_some(), spawned);

    if let Some(check) = saved.current() {
        assert_eq!(check.unresolved(), Some(row.ticket.attempt_id.as_str()));
        assert!(check.held() && check.probe.is_none());
    }
}
