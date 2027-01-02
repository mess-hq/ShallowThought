//! A live owner must distinguish delivery loss, contradictory guard
//! evidence and an owner that really disappeared.

use super::super::super::super::qualification::owner::recover;
use super::failures::ready;
use super::*;

// Exercise a lost first trial at the exact build boundary. Only a new
// scratch tree and a nonoverlapping start may add an execution charge.
#[derive(Clone, Copy, Debug)]
enum Trial {
    Fresh,
    Missing,
    Invalid,
    Reused,
    Overlap,
    Future,
}

impl Trial {
    const FAULTS: [Self; 5] = [
        Self::Missing,
        Self::Invalid,
        Self::Reused,
        Self::Overlap,
        Self::Future,
    ];

    fn apply(self, row: &mut go::Row) {
        assert!(row.input_sha256.is_some());
        row.since_us = 2000;
        match self {
            Self::Fresh => {}
            Self::Missing => row.tree = None,
            Self::Invalid => row.tree = Some(".tho-trial/other".into()),
            Self::Reused => row.tree = Some(".tho-phase-1".into()),
            Self::Overlap => row.since_us -= 1,
            Self::Future => row.since_us = 100_000_000,
        }
    }
}

fn interrupted_trial(fault: Trial) -> (Home, State, bool) {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let acknowledged = std::cell::Cell::new(false);

    let stage = |row: &mut go::Row| {
        if row.input_sha256.is_some() {
            fault.apply(row);
        }

        Ok(())
    };

    let lose = |row: &mut go::Row| {
        if row.input_sha256.is_some() {
            acknowledged.set(true);
            return Err(go::Error::Lost);
        }

        Ok(())
    };

    let mut guard = Synthetic {
        claim: consent.id().into(),
        clock: Some(job.clock()),
        stage: Some(&stage),
        change: Some(&lose),
        ..Default::default()
    };
    assert!(job.execute(&mut guard).is_err());
    assert!(guard.closed);
    assert_eq!(guard.attempts.len(), 2);
    let read = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
    let build = read.state.intents[0].progress.as_ref().unwrap();
    assert_eq!(
        build.since_us + build.final_reading.as_ref().unwrap().usage.wall_us,
        2000
    );
    assert!(read.result.is_none() && read.state.pending() && read.state.held());
    (home, read.state, acknowledged.get())
}

#[test]
fn live_qualification_checks_phase_order_before_acknowledging_a_trial() {
    for fault in Trial::FAULTS {
        let (home, state, acknowledged) = interrupted_trial(fault);
        assert!(!acknowledged, "accepted {fault:?}");
        assert!(state.intents[1].progress.is_none());
        assert!(matches!(
            state.end,
            Some(End::InvalidGuard { row: Some(_), .. })
        ));
        let view = home.lab.read().evaluator(None, Part::Checks);
        assert!(
            view.contains("2 confirmed starts") && view.contains("Slot held"),
            "{view}"
        );
    }
}

#[test]
fn copied_qualification_checks_phase_order_even_without_the_last_receipt() {
    let (home, mut state, acknowledged) = interrupted_trial(Trial::Fresh);
    assert!(acknowledged);
    assert_eq!(state.end, Some(End::DeliveryLost));
    let valid = state.intents[1].progress.clone().unwrap();

    for fault in [Trial::Fresh].into_iter().chain(Trial::FAULTS) {
        let mut trial = valid.clone();
        fault.apply(&mut trial);
        state.intents[1].progress = Some(trial);
        integrity::write_state(&home, &state);
        let copy = proof::copy(&home);
        let read = reopen(
            copy.path(),
            &home.trust.preparation,
            &state.consent.terms.id,
        );
        let saved = Review::load(copy.path(), &home.lab.proposal).unwrap();
        let view = saved.evaluator(None, Part::Checks);

        if matches!(fault, Trial::Fresh) {
            assert!(read.unwrap().state.held());
            assert!(
                view.contains("3 confirmed starts") && view.contains("Slot held"),
                "{view}"
            );
        } else {
            assert!(read.is_err(), "credited {fault:?}");
            assert!(!view.contains("confirmed starts"), "{view}");
        }
    }
}

#[test]
fn refused_phases_stay_spent_without_inventing_a_charge_or_disposal() {
    for (phase, disposal_lost) in [(1, false), (2, false), (2, true)] {
        let home = walkthrough();
        let (lock, consent, job) = ready(&home);
        let mut driver = Synthetic {
            claim: consent.id().into(),
            clock: Some(job.clock()),
            refuse_phase: Some(phase),
            disposal_lost,
            ..Default::default()
        };
        assert!(job.execute(&mut driver).is_err());
        assert_eq!(driver.attempts.len(), phase);
        assert_eq!(driver.closed, phase > 1);
        drop(job);
        drop(lock);
        let next = Arc::new(HomeLock::held(&home.lab.home));
        recover(&mut home.lab.db()).unwrap();
        let copy = proof::copy(&home);
        let read = reopen(copy.path(), &home.trust.preparation, consent.id()).unwrap();
        assert!(read.result.is_none() && !read.state.pending());
        assert_eq!(read.state.held(), disposal_lost);
        assert_eq!(read.state.closed.is_some(), phase > 1 && !disposal_lost);
        assert_eq!(slot_free(&home.lab.db()).is_err(), disposal_lost);
        assert!(claim(&home, &next, &consent).is_err());
        let review = Review::load(copy.path(), &home.lab.proposal).unwrap();
        let view = review.evaluator(None, Part::Checks);
        assert!(view.contains("refused before dispatch"), "{view}");
        assert!(view.contains("18 reservations"));
        assert!(view.contains(&format!("{} confirmed starts", (phase - 1) * 2)));
        assert!(!view.contains("possible additional charge"));
        assert_eq!(view.contains("Slot held"), disposal_lost);

        if phase == 2 && !disposal_lost {
            let mut state = read.state;
            let intent = &state.intents[1];
            state.end = Some(End::Unsent {
                at_ms: intent.at_ms - 1,
            });
            integrity::write_state(&home, &state);
            assert!(reopen(&home.lab.home, &home.trust.preparation, consent.id()).is_err());
        }
    }
}

#[test]
fn interrupted_delivery_or_wrong_witness_holds_the_slot_on_two_successors() {
    for fault in [
        "loss",
        "refusal after checkpoint",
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
                    "refusal after checkpoint" => return Err(go::Error::Unsent),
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
            clock: Some(job.clock()),
            change: Some(&break_delivery),
            ..Default::default()
        };
        assert!(job.execute(&mut driver).is_err(), "{fault}");
        assert_eq!(driver.attempts.len(), 2);
        assert!(driver.closed);
        let attempts = driver.attempts;
        drop(job);
        drop(lock);
        for _ in 0..2 {
            let next = Arc::new(HomeLock::held(&home.lab.home));
            recover(&mut home.lab.db()).unwrap();
            let read = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
            assert!(read.state.pending() && read.state.held() && read.result.is_none());
            assert!(read.state.intents[1].progress.as_ref().unwrap().steps[0].started);

            let reason = if matches!(fault, "loss" | "refusal after checkpoint") {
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
            assert_eq!(attempts.len(), 2);
        }
    }
}

#[test]
fn all_receipts_without_confirmed_guard_exit_cannot_release_the_slot() {
    let home = walkthrough();
    let (lock, consent, job) = ready(&home);
    let mut driver = Synthetic {
        claim: consent.id().into(),
        clock: Some(job.clock()),
        disposal_lost: true,
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 18);
    drop(job);
    drop(lock);
    for restart in 0..2 {
        if restart == 1 {
            home.lab.decide(Choice::Withdraw);
        }

        let _successor = HomeLock::held(&home.lab.home);
        recover(&mut home.lab.db()).unwrap();
        let reading = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
        assert!(reading.state.held() && !reading.state.pending() && reading.result.is_none());
        assert_eq!(reading.state.end, Some(End::DisposalLost));
        assert_eq!(home.counts(), (1, 18, 1));
        let status = crate::experiment::planning::questions::check_blocked_status(
            &home.lab.home,
            &home.lab.proposal,
            "unresolved",
        );
        assert_eq!(status["unsettled_id"], consent.id());
    }
}

#[test]
fn a_lost_link_retains_the_compiler_and_latest_known_charges() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let mut driver = Synthetic {
        claim: consent.id().into(),
        clock: Some(job.clock()),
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
        clock: Some(job.clock()),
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
