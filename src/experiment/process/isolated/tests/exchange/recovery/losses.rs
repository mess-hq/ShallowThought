//! Deterministic interleavings around the real owner's checkpoints.

use std::sync::Barrier;
use std::thread;

use rusqlite::Connection;

use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::execution::{Cleanup, Status};

const BUILD: &str = "x-build";
const FIRST: &str = "x-trial-1";
const SECOND: &str = "x-trial-2";

#[test]
fn every_id_is_reserved_or_none_is() {
    let root = new_slot();
    let dir = root.path();

    for last in ["", "y-trial-1", "x-trial-3"] {
        let (host, _root) = fixture(dir, &correct());
        let mut ids = ["y-build", "y-trial-1", "y-trial-2", last].into_iter();
        let assignment =
            assignment::freeze_with(&THREE, host.selection(), ("double", &host.source), |_| {
                ids.next().unwrap().to_owned()
            });

        if last == "x-trial-3" {
            run(dir, &THREE, "x").unwrap();
            let before = starts(dir);
            let refused = execute(dir, host, assignment.unwrap(), |_| Ok(()));
            assert!(matches!(refused, Err(Error::Spent)));
            assert_eq!(starts(dir), before);
        } else {
            assert!(assignment.is_err());
            assert!(starts(dir).is_empty());
        }
    }

    // No earlier ID of the rejected assignment was spent.
    run(dir, &THREE, "y").unwrap();
    assert_eq!(starts(dir).len(), 10);
}

#[test]
fn simultaneous_claimants_have_one_winner() {
    let root = new_slot();
    let dir = root.path();
    let gate = Barrier::new(2);

    let compete = || {
        let (host, _root) = fixture(dir, &correct());
        let evidence = assignment(&host, &CONTROLS, "x");
        gate.wait();
        execute(dir, host, evidence, |_| Ok(())).map(|_| ())
    };

    thread::scope(|s| {
        let other = s.spawn(compete);
        let results = [compete(), other.join().unwrap()];
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            results
                .iter()
                .any(|r| matches!(r, Err(Error::Held | Error::Spent)))
        );
    });

    assert_eq!(starts(dir).len(), 4);
    assert_eq!(Snapshot::inspect(dir).unwrap().history.checks.len(), 1);
}

#[test]
fn a_spent_deadline_cannot_be_refilled_by_reopening() {
    let root = new_slot();
    let dir = root.path();
    let (mut host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");
    host.deadline = Instant::now();
    let live = execute(dir, host, evidence, |_| Ok(())).unwrap();
    assert_eq!(build(&live).status, Status::Timeout);
    let saved = Snapshot::inspect(dir).unwrap();
    let check = saved.current().unwrap();
    assert_eq!(check.groups.len(), 1);
    assert!(check.groups[0].is_empty());
    assert_eq!(check.disposal, Some(Disposal::NoArtifact));
    assert_eq!(screen(&check.bundle.as_ref().unwrap().1), screen(&live));
    assert!(matches!(run(dir, &THREE, "x"), Err(Error::Spent)));
    assert!(starts(dir).is_empty());
}

fn interrupt_after_build(dir: &Path, prefix: &str) -> Snapshot {
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, prefix);
    let manifest = evidence.frozen(&host.selection(), &host.source).unwrap();
    let build = format!("{prefix}-build");

    let lost = execute(dir, host, evidence, |point| match point {
        Point::Recorded(id) if id == build => Err(Error::Interrupted),
        _ => Ok(()),
    });

    assert!(matches!(lost, Err(Error::Interrupted)));
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(!saved.damaged);
    let check = saved.current().unwrap();
    assert_eq!(check.frozen(), manifest);
    assert_eq!(check.ids[0], build);
    assert_eq!(check.records.len(), 1);
    assert_eq!(check.observed(0), Some("completed · record verified"));
    assert!(check.bundle.is_none() && check.held());
    saved
}

fn confirm(dir: &Path, tip: &journal::Tip) -> Result<()> {
    Writer::open(dir)?.reconcile(tip, SimulatedCleanup::Confirmed)
}

#[test]
fn losing_the_artifact_after_the_build_cannot_restart_the_budget() {
    let root = new_slot();
    let dir = root.path();
    let saved = interrupt_after_build(dir, "x");
    let check = saved.current().unwrap();
    assert_eq!(check.groups, [starts(dir)]);
    assert_eq!(check.groups[0].len(), 2);
    assert!(saved.trace().contains("x-trial-1 · never started"));
    assert!(matches!(run(dir, &THREE, "x"), Err(Error::Held)));
    assert!(matches!(run(dir, &THREE, "y"), Err(Error::Held)));

    for _ in 0..2 {
        confirm(dir, &saved.tip).unwrap();
    }

    let settled = Snapshot::inspect(dir).unwrap();
    let old = settled.current().unwrap();
    assert_eq!(check.deadline_ms, old.deadline_ms);
    assert_eq!(old.records[0].raw, check.records[0].raw);
    assert!(old.cleared && old.bundle.is_none() && old.disposal.is_none());
    assert_eq!(old.frozen(), check.frozen());
    assert!(matches!(run(dir, &THREE, "x"), Err(Error::Spent)));
    // Even the never-dispatched last ID cannot be borrowed by a new build.
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment::freeze_as(
        &CONTROLS,
        host.selection(),
        ("double", &host.source),
        "x-trial-3",
        "y",
    )
    .unwrap();
    let refused = execute(dir, host, evidence, |_| Ok(()));
    assert!(matches!(refused, Err(Error::Spent)));
    assert_eq!(starts(dir).len(), 2);
    passed(&run(dir, &CONTROLS, "y").unwrap(), &correct());
    assert_eq!(starts(dir).len(), 6);
    assert!(matches!(confirm(dir, &saved.tip), Err(Error::Lost)));
}

#[test]
fn a_stale_confirmation_cannot_clear_a_later_hold() {
    let root = new_slot();
    let dir = root.path();
    let x = interrupt_after_build(dir, "x");
    confirm(dir, &x.tip).unwrap();
    assert_eq!(starts(dir).len(), 2);

    let y = interrupt_after_build(dir, "y");
    assert_ne!(y.tip, x.tip);
    assert_eq!(starts(dir).len(), 4);

    let stale = confirm(dir, &x.tip);
    assert!(matches!(stale, Err(Error::Lost)), "got {stale:?}");
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(!saved.damaged);
    assert_eq!(saved.tip, y.tip);
    let check = saved.current().unwrap();
    assert_eq!(check.records.len(), 1);
    assert_eq!(check.records[0].raw, y.current().unwrap().records[0].raw);
    assert!(check.bundle.is_none() && check.held());
    assert!(matches!(run(dir, &CONTROLS, "z"), Err(Error::Held)));
    assert_eq!(starts(dir).len(), 4);

    confirm(dir, &y.tip).unwrap();
    let cleared = Snapshot::inspect(dir).unwrap();
    assert!(!cleared.current().unwrap().held());
    confirm(dir, &y.tip).unwrap();
    assert_eq!(Snapshot::inspect(dir).unwrap().tip, cleared.tip);
    assert!(matches!(run(dir, &THREE, "x"), Err(Error::Spent)));
    assert!(matches!(run(dir, &THREE, "y"), Err(Error::Spent)));
    assert_eq!(starts(dir).len(), 4);
    passed(&run(dir, &CONTROLS, "z").unwrap(), &correct());
    assert_eq!(starts(dir).len(), 8);
}

#[test]
fn a_failed_intent_launches_nothing_for_that_attempt() {
    let root = new_slot();
    let dir = root.path();
    let db = Connection::open(dir.join(journal::NAME)).unwrap();
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");

    let failed = execute(dir, host, evidence, |point| {
        if let Point::Recorded(FIRST) = point {
            db.execute_batch("BEGIN IMMEDIATE")?;
        }

        Ok(())
    });

    assert!(matches!(failed, Err(Error::Sql(_))));
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(starts(dir).len(), 3);
    let saved = Snapshot::inspect(dir).unwrap();
    let check = saved.current().unwrap();
    assert!(check.held() && check.bundle.is_none());
    assert_eq!(check.records.len(), 2);
    assert_eq!(check.groups.len(), 2);
    assert!(saved.trace().contains("x-trial-2 · never started"));
}

#[test]
fn the_same_intent_can_mean_either_side_of_spawn() {
    for spawned in [false, true] {
        let root = new_slot();
        let dir = root.path();
        let db = Connection::open(dir.join(journal::NAME)).unwrap();
        let (host, _root) = fixture(dir, &correct());
        let evidence = assignment(&host, &THREE, "x");
        let cancel = Arc::clone(&host.cancel);

        let failed = execute(dir, host, evidence, |point| match point {
            Point::Intent(SECOND) if !spawned => Err(Error::Interrupted),
            // No lock wait is allowed while a program is unwatched.
            Point::Intent(SECOND) => Ok(db.execute_batch("BEGIN IMMEDIATE")?),
            _ => Ok(()),
        });

        if spawned {
            db.execute_batch("ROLLBACK").unwrap();
            assert!(matches!(failed, Err(Error::Sql(_))));
        } else {
            assert!(matches!(failed, Err(Error::Interrupted)));
        }

        assert_eq!(cancel.load(Ordering::Acquire), spawned);
        let saved = Snapshot::inspect(dir).unwrap();
        let check = saved.current().unwrap();
        assert_eq!(check.unresolved(), Some(SECOND));
        assert!(check.held() && check.bundle.is_none());
        assert_eq!(check.records.len(), 2);
        assert_eq!(check.groups.len(), 3);
        assert!(check.groups[2].is_empty());
        assert!(
            saved
                .trace()
                .contains("x-trial-2 · intent · launch possible")
        );
        assert!(matches!(run(dir, &THREE, "x"), Err(Error::Held)));
        assert!(matches!(run(dir, &THREE, "y"), Err(Error::Held)));
        assert_eq!(starts(dir).len(), 3 + usize::from(spawned));
    }
}

#[test]
fn a_failed_compiler_checkpoint_cancels_before_the_linker() {
    let root = new_slot();
    let dir = root.path();
    let db = Connection::open(dir.join(journal::NAME)).unwrap();
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");
    let cancel = Arc::clone(&host.cancel);
    let immediate = Rc::new(Cell::new(false));
    let observed = Rc::clone(&immediate);

    host.hook(move |event| {
        if let Event::Started(_) = event {
            observed.set(cancel.load(Ordering::Acquire));
        }
    });

    let failed = execute(dir, host, evidence, |point| {
        if let Point::Intent(BUILD) = point {
            db.execute_batch("BEGIN IMMEDIATE")?;
        }

        Ok(())
    });

    assert!(matches!(failed, Err(Error::Sql(_))));
    assert!(immediate.get());
    assert_eq!(starts(dir).len(), 1);
    assert_eq!(
        Snapshot::inspect(dir)
            .unwrap()
            .current()
            .unwrap()
            .unresolved(),
        Some(BUILD)
    );
}

#[test]
fn an_actual_uncertain_receipt_preserves_the_first_mismatch() {
    let root = new_slot();
    let dir = root.path();
    let (host, _root) = fixture(dir, &assignment::zero_is_positive());
    host.lose(4);
    let evidence = assignment(&host, &THREE, "x");
    let live = execute(dir, host, evidence, |_| Ok(())).unwrap();
    let saved = Snapshot::inspect(dir).unwrap();
    let check = saved.current().unwrap();
    let (_, replay) = check.bundle.as_ref().unwrap();
    assert_eq!(screen(replay), screen(&live));
    assert_eq!(finding(replay).outcome(), Outcome::Failed);
    assert_eq!(finding(replay).decisive.as_deref(), Some(ZERO));
    let second = trial(replay, ONE);
    assert_eq!(second.status, Status::Uncertain);
    assert_eq!(second.cleanup, Cleanup::Unknown);
    assert_eq!(check.unresolved(), Some(SECOND));
    assert!(
        saved
            .trace()
            .contains("x-trial-2 · uncertain · record verified")
    );
    assert_eq!(check.disposal, Some(Disposal::Released));
    assert_eq!(check.cleanup, Some(false));
    assert!(matches!(run(dir, &THREE, "y"), Err(Error::Held)));
    assert_eq!(starts(dir).len(), 4);
}

#[test]
fn failed_disposal_preserves_the_decision_and_the_hold() {
    for cleanup_confirmed in [true, false] {
        let root = new_slot();
        let dir = root.path();
        let (host, _root) = fixture(dir, &correct());
        let home = host.runner.home().to_owned();
        let evidence = assignment(&host, &CONTROLS, "x");

        if !cleanup_confirmed {
            host.lose(4);
        }

        // Remove the artifact only after the exchange is committed, before disposal.
        let live = execute(dir, host, evidence, |point| match point {
            Point::Saved => Ok(take_artifact(&home)?),
            _ => Ok(()),
        })
        .unwrap();

        let saved = Snapshot::inspect(dir).unwrap();
        let check = saved.current().unwrap();
        assert_eq!(check.disposal, Some(Disposal::Failed));
        assert_eq!(check.cleanup, Some(cleanup_confirmed));
        assert!(check.held());
        let (raw, replay) = check.bundle.as_ref().unwrap();
        assert!(!raw.contains(home.to_str().unwrap()));
        assert_eq!(screen(replay), screen(&live));

        let trace = saved.trace();
        assert!(!trace.contains(home.to_str().unwrap()));
        assert!(trace.contains(&screen(replay)));

        let warning = if cleanup_confirmed {
            passed(replay, &correct());
            assert!(!trace.contains("Cleanup unconfirmed"));
            "Artifact disposal failed · new work blocked · simulated"
        } else {
            "Artifact disposal failed · Cleanup unconfirmed · new work blocked · simulated"
        };

        assert_eq!(trace.lines().last(), Some(warning), "{trace}");
        println!("{trace}");
        assert!(matches!(run(dir, &CONTROLS, "y"), Err(Error::Held)));
        assert_eq!(starts(dir).len(), 4);

        confirm(dir, &saved.tip).unwrap();
        let cleared = Snapshot::inspect(dir).unwrap();
        let (kept, _) = cleared.current().unwrap().bundle.as_ref().unwrap();
        assert_eq!(kept, raw);
        let trace = cleared.trace();
        assert!(trace.contains("Cleanup independently confirmed"));
        assert!(!trace.contains("new work blocked"));
    }
}

fn take_artifact(home: &Path) -> io::Result<()> {
    for entry in fs::read_dir(home)? {
        let path = entry?.path();

        if path.join("artifact").exists() {
            return fs::remove_dir_all(path);
        }
    }

    Err(io::ErrorKind::NotFound.into())
}
