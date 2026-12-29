//! A live owner must distinguish delivery loss, contradictory guard
//! evidence and an owner that really disappeared.

use super::super::super::super::qualification::owner::recover;
use super::failures::ready;
use super::*;

#[test]
fn interrupted_delivery_or_wrong_witness_holds_the_slot_on_two_successors() {
    for fault in [
        "loss",
        "foreign",
        "different image",
        "erased exec",
        "duplicate build",
        "healthy kill",
        "missing EOF",
        "oversize",
    ] {
        let home = walkthrough();
        let (lock, consent, job) = ready(&home);

        let break_delivery = |row: &mut go::Row| {
            if row.input_sha256.is_some() {
                match fault {
                    "foreign" => row.attempt = "another-consent-2".into(),
                    "different image" => {
                        row.steps[0].executed_sha256 = Some(digest(b"wrong artifact"))
                    }
                    "erased exec" => row.steps[0].started = false,
                    "duplicate build" => row.attempt = format!("{}-1", consent.id()),
                    "healthy kill" => {
                        row.intervention = row.steps[0].released.clone();
                        row.kill_sent = Some(true);
                    }
                    "missing EOF" => row.steps[0].capture = None,
                    "oversize" => row.steps[0].stdout.resize(4097, b'x'),
                    _ => return Err(go::Error::Lost),
                }
            }

            Ok(())
        };

        let mut driver = Synthetic {
            claim: consent.id().into(),
            change: Some(&break_delivery),
            ..Default::default()
        };
        assert!(job.execute(&mut driver).is_err(), "{fault}");
        assert_eq!(driver.attempts.len(), 2);
        assert!(driver.closed);
        drop(job);
        drop(lock);
        for _ in 0..2 {
            let next = Arc::new(HomeLock::held(&home.lab.home));
            recover(&mut home.lab.db()).unwrap();
            let read = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
            assert!(read.state.pending() && read.state.held() && read.result.is_none());
            assert!(read.state.intents[1].progress.as_ref().unwrap().steps[0].started);

            let reason = if fault == "loss" {
                assert_eq!(read.state.end, Some(End::DeliveryLost));
                "delivery unconfirmed"
            } else {
                let Some(End::InvalidGuard { row, sha256, .. }) = &read.state.end else {
                    panic!("guard rejection missing");
                };
                assert_eq!(row.is_some(), fault != "oversize");

                if let Some(rejected) = row {
                    assert_eq!(&hash(rejected).unwrap(), sha256);
                    assert_ne!(Some(rejected), read.state.intents[1].progress.as_ref());
                }

                "guard evidence rejected"
            };

            assert_eq!(home.counts(), (1, 18, 1));
            assert!(claim(&home, &next, &consent).is_err());
            assert!(slot_free(&home.lab.db()).is_err());
            let view = home.lab.read().evaluator(None, Part::Checks);
            assert!(
                view.contains("missing receipt")
                    && view.contains("Slot held")
                    && view.contains(reason)
                    && !view.contains("owner lost"),
                "{view}"
            );
            assert_eq!(driver.attempts.len(), 2);
        }
    }
}

#[test]
fn all_receipts_without_confirmed_guard_exit_cannot_release_the_slot() {
    let home = walkthrough();
    let (lock, consent, job) = ready(&home);
    let mut driver = Synthetic {
        claim: consent.id().into(),
        disposal_lost: true,
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 18);
    drop(job);
    drop(lock);
    for _ in 0..2 {
        let _successor = HomeLock::held(&home.lab.home);
        recover(&mut home.lab.db()).unwrap();
        let reading = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
        assert!(reading.state.held() && !reading.state.pending() && reading.result.is_none());
        assert_eq!(reading.state.end, Some(End::DisposalLost));
        assert_eq!(home.counts(), (1, 18, 1));
    }
}

#[test]
fn a_lost_link_retains_the_compiler_and_latest_known_charges() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let mut driver = Synthetic {
        claim: consent.id().into(),
        change: Some(&|_| Err(go::Error::Lost)),
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 1);
    let copy = proof::copy(&home);

    for _ in 0..2 {
        let review = Review::load(copy.path(), &home.lab.proposal).unwrap();
        for view in [
            review.evaluator(None, Part::Checks),
            review.evaluator(Some(1), Part::History),
        ] {
            assert!(
                view.contains("2 confirmed starts") && view.contains("Slot held"),
                "{view}"
            );
            assert!(view.contains("possible additional charge"));
            assert!(
                view.contains("minimum · CPU 100 µs · phase wall 210 µs"),
                "{view}"
            );
        }
    }

    assert_eq!(driver.attempts.len(), 1);
}

#[test]
fn an_active_grant_can_be_cancelled_without_declaring_an_interruption() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let trials: Vec<_> = consent.record.terms.assignment.attempts().skip(1).collect();

    let pause = |row: &mut go::Row| {
        if row.attempt == trials[0] {
            row.steps[0].stdout.clear();
        } else if row.attempt == trials[1] {
            let review = home.lab.read();
            let view = review.evaluator(None, Part::Checks);
            assert!(view.contains("Failed a control so far"), "{view}");
            assert!(!view.contains("interruption") && !view.contains("owner lost"));
            assert!(view.contains("awaiting receipt"));
            assert_eq!(review.cancellable(), Some(consent.id()));
            assert!(review.unsettled().is_none());
            job.cancel().unwrap();
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().into(),
        change: Some(&pause),
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 3);
    let review = home.lab.read();
    assert!(review.cancellable().is_none() && review.unsettled().is_none());
    let view = review.evaluator(None, Part::Checks);
    assert!(view.contains("No published verdict · cancelled"), "{view}");
    assert!(
        view.contains("Failed a control before interruption"),
        "{view}"
    );
    assert!(view.contains("cleanup settled"), "{view}");
}
