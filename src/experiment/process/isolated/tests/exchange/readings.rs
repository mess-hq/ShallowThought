//! The three readings of contract v1 that the runner documented, held to by
//! both sides: what a refusal before launch, a linker that never started and
//! an ID that cannot be used turn into.

use std::cell::Cell;
use std::sync::atomic::Ordering;

use rustix::process::{WaitId, WaitIdOptions, waitid};

use super::assignment::*;
use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::execution::{Cleanup, Status};

#[test]
fn an_expired_or_cancelled_build_never_started() {
    for status in [Status::Timeout, Status::Cancelled] {
        let (mut host, _root) = Host::simulated(&correct());

        if status == Status::Timeout {
            host.deadline = Instant::now();
        } else {
            host.cancel.store(true, Ordering::Relaxed);
        }

        let exchange = host.submit(&CONTROLS, "x").unwrap();
        assert_eq!(host.launches(), 0);

        for replay in &Reopened::from(host, exchange).replays {
            assert_eq!(build(replay).status, status);
            assert_eq!(build(replay).cleanup, Cleanup::NotStarted);
            assert_eq!(finding(replay).outcome(), Outcome::Incomplete);
        }
    }
}

#[test]
fn a_cancellation_between_trials_keeps_the_first() {
    let (mut host, _root) = Host::simulated(&correct());
    let (cancel, started) = (Arc::clone(&host.cancel), Cell::new(0));
    host.hook(move |event| {
        if let Event::Started(pid) = event {
            started.set(started.get() + 1);

            // Two launches built the program. Let its first instance finish.
            if started.get() == 3 {
                let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
                waitid(WaitId::Pid(pid), options).unwrap();
                cancel.store(true, Ordering::Relaxed);
            }
        }
    });
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.launches(), 3);
    second_never_started(&Reopened::from(host, exchange), Status::Cancelled);
}

#[test]
fn a_deadline_that_passes_between_trials_keeps_the_first() {
    let (mut host, _root) = Host::simulated(&correct());
    let evidence = freeze(&CONTROLS, host.selection(), ("double", &correct()), "x").unwrap();
    let result = evidence.submit::<Failed, _>(&mut Ledger::default(), |request, input| {
        if request.attempt == "x-trial-2" {
            host.deadline = Instant::now();
        }

        host.dispatch(request, input)
    });
    let (bytes, live) = result.unwrap();
    assert_eq!(host.launches(), 3);
    let exchange = Exchange {
        bytes,
        live,
        disposed: Ok(()),
    };
    second_never_started(&Reopened::from(host, exchange), Status::Timeout);
}

fn second_never_started(reopened: &Reopened, status: Status) {
    for replay in &reopened.replays {
        assert_eq!(finding(replay).outcome(), Outcome::Incomplete);
        assert_eq!(finding(replay).judgments[ZERO], Judgment::Matched);
        assert_eq!(trial(replay, ONE).status, status);
        assert_eq!(trial(replay, ONE).cleanup, Cleanup::NotStarted);
        assert!(trial(replay, ONE).stdout.is_empty());
    }
}

#[test]
fn a_linker_that_cannot_start_is_an_io_error_after_confirmed_cleanup() {
    let source = format!("#compile echo compiled\n{}", correct());
    let (mut host, _root) = Host::simulated(&source);
    host.runner.backend().unlaunched.set(Some(2));
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!((host.launches(), host.dispatched()), (2, vec!["x-build"]));

    for replay in &Reopened::from(host, exchange).replays {
        let build = build(replay);
        assert_eq!((build.status, build.code), (Status::IoError, None));
        assert_eq!(build.cleanup, Cleanup::Confirmed);
        assert_eq!(build.artifact_sha256, None);
        assert_eq!(build.stdout, b"compiled\n");
        assert!(
            screen(replay).contains("the launcher stopped before the program"),
            "{}",
            screen(replay)
        );
        assert_eq!(finding(replay).outcome(), Outcome::Incomplete);
    }
}

#[test]
fn an_id_that_cannot_be_used_launches_nothing() {
    // The build's own ID would do. Only a trial's is too long.
    let (mut host, _root) = Host::simulated(&correct());
    let long = "x".repeat(122);
    assert_eq!(format!("{long}-build").len(), 128);
    assert!(host.submit(&CONTROLS, &long).is_err());
    assert_eq!((host.launches(), host.sent.len()), (0, 0));

    // An earlier exchange spent every ID, and this ledger has not seen it. In
    // the second round the build's ID is new, so checking that one alone would
    // launch it before a trial is refused.
    let (mut host, _root) = Host::simulated(&correct());
    host.submit(&CONTROLS, "x").unwrap();
    let (launches, sent) = (host.launches(), host.sent.len());
    let program = ("double", &*correct());

    for build in ["x-build", "y-build"] {
        let evidence = freeze_as(&CONTROLS, host.selection(), program, build, "x").unwrap();
        let again = host.exchange(evidence, &mut Ledger::default());
        assert!(matches!(again, Err(Failed::Attempt(InvalidAttempt))));
        assert_eq!((host.launches(), host.sent.len()), (launches, sent));
    }

    // One ledger for two hosts notices what neither runner can.
    let mut ledger = Ledger::default();
    let mut hosts = [(); 2].map(|()| Host::simulated(&correct()));

    for (i, (host, _root)) in hosts.iter_mut().enumerate() {
        let evidence = freeze(&CONTROLS, host.selection(), program, "x").unwrap();
        let result = host.exchange(evidence, &mut ledger);
        assert_eq!(result.is_ok(), i == 0);
        assert_eq!(host.launches(), if i == 0 { 4 } else { 0 });
    }
}
