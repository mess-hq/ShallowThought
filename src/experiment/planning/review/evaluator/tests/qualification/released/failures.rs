//! Inject failures at the durable owner handoff, without a guest.

use super::super::super::super::qualification::owner::recover;
use super::*;

fn confirm(home: &Home) -> Confirmation {
    ask(home, &["4824821"]).0.unwrap()
}

fn ready(home: &Home) -> (Arc<HomeLock>, Confirmation, Job) {
    let consent = confirm(home);
    let lock = Arc::new(HomeLock::held(&home.lab.home));
    let job = claim(home, &lock, &consent).unwrap();
    (lock, consent, job)
}

#[test]
fn confirmations_race_on_one_slot_and_an_authority_change_spends_no_second_grant() {
    for duplicate in [false, true] {
        let home = walkthrough();
        let first = confirm(&home);

        let second = if duplicate {
            first.clone()
        } else {
            confirm(&home)
        };

        let lock = Arc::new(HomeLock::held(&home.lab.home));
        let (a, b) = races::race(
            || claim(&home, &lock, &first),
            || claim(&home, &lock, &second),
        );
        assert_ne!(a.is_ok(), b.is_ok());
        assert_eq!(home.counts(), (1, 18, 1));
        home.lab.decide(Choice::Withdraw);
        let mut runner = Synthetic::default();
        assert!(a.or(b).unwrap().execute(&mut runner).is_err());
        assert!(runner.attempts.is_empty() && !runner.closed);
        assert_eq!(home.counts(), (1, 18, 0));
        assert!(claim(&home, &lock, &first).is_err());
        assert!(claim(&home, &lock, &second).is_err());
    }
}

#[test]
fn substituted_boundary_or_assignment_cannot_spend_consent() {
    let home = walkthrough();
    let receipt = confirm(&home);
    let lock = Arc::new(HomeLock::held(&home.lab.home));
    let mut next = selection();
    next.candidate.compiler_sha256 = digest(b"different compiler");
    let mut changed = Policy::installed(&home.lab.home, 0, 0, next, |_| Ok(selection())).unwrap();
    changed.pins.mode = Mode::Simulated;
    assert!(Job::claim(&lock, &receipt, "abc", changed, Signals::default()).is_err());
    home.lab
        .db()
        .execute("DELETE FROM assignment_links", [])
        .unwrap();
    assert!(claim(&home, &lock, &receipt).is_err());
    assert!(!storage::held(&home.lab.db()).unwrap());
}

#[test]
fn withdrawal_after_intent_keeps_the_late_receipt_and_retires_the_artifact() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);

    let withdraw = |row: &mut go::Row| {
        if row.input_sha256.is_some() {
            home.lab.decide(Choice::Withdraw);
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().into(),
        change: Some(&withdraw),
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 2);
    assert!(driver.closed);
    let read = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
    assert_eq!(read.state.end, Some(End::Retired));
    assert!(read.state.intents[1].receipt.as_ref().unwrap().late);
    assert!(read.result.is_none() && !read.state.held());
    assert_eq!(home.counts(), (1, 18, 0));
}

#[test]
fn interrupted_delivery_or_wrong_witness_holds_the_slot_on_two_successors() {
    for fault in [
        "loss",
        "foreign",
        "different image",
        "erased exec",
        "duplicate build",
        "missing EOF",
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
                    "missing EOF" => row.steps[0].capture = None,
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
            assert_eq!(home.counts(), (1, 18, 1));
            assert!(claim(&home, &next, &consent).is_err());
            assert!(slot_free(&home.lab.db()).is_err());
            let view = home.lab.read().evaluator(None, Part::Checks);
            assert!(
                view.contains("missing receipt") && view.contains("Slot held"),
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
        assert_eq!(home.counts(), (1, 18, 1));
    }
}

#[test]
fn decisive_mismatch_survives_later_exit_zero_truncation() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let last = consent.record.terms.assignment.attempts().last().unwrap();

    let truncate = |row: &mut go::Row| {
        if row.attempt == last {
            let step = &mut row.steps[0];
            step.stdout.resize(4096, b' ');
            step.truncated = true;
            step.stdout_discarded = 1;
            step.capture = Some(go::Capture::FinalDrain);
            row.stop = Some(go::Stop::Output);
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().into(),
        replace: true,
        change: Some(&truncate),
        ..Default::default()
    };
    job.execute(&mut driver).unwrap();
    assert_eq!(driver.attempts.len(), 18);
    let reading = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
    assert_eq!(
        reading.result.unwrap().findings[0].outcome(),
        controls::Outcome::Failed
    );
    let view = home.lab.read().evaluator(None, Part::Checks);
    assert!(
        view.contains("truncated true")
            && view.contains("output stop requested false")
            && view.contains("exit 0")
            && view.contains("receipt output_limit"),
        "{view}"
    );
}

#[test]
fn a_lost_final_dispatch_keeps_verified_earlier_failures_private_and_visible() {
    let home = walkthrough();
    let (_lock, consent, job) = ready(&home);
    let last = consent.record.terms.assignment.attempts().last().unwrap();

    let loss = |row: &mut go::Row| {
        if row.attempt == last {
            return Err(go::Error::Lost);
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().into(),
        replace: true,
        change: Some(&loss),
        ..Default::default()
    };
    assert!(job.execute(&mut driver).is_err());
    assert_eq!(driver.attempts.len(), 18);

    for _ in 0..2 {
        let view = home.lab.read().evaluator(None, Part::Checks);
        assert!(view.contains("No published verdict"), "{view}");
        assert!(
            view.contains("Failed a control before interruption"),
            "{view}"
        );
        assert!(
            view.contains("17 receipts") && view.contains("Slot held"),
            "{view}"
        );
        assert!(!view.contains("tree-failed-then-ok"));
    }
}

#[test]
fn nonzero_link_prevents_every_trial_but_a_nonzero_trial_is_independent() {
    for link in [true, false] {
        let home = walkthrough();
        let (_lock, consent, job) = ready(&home);
        let which = consent
            .record
            .terms
            .assignment
            .attempts()
            .nth(usize::from(!link))
            .unwrap();

        let fail = |row: &mut go::Row| {
            if row.attempt == which {
                let step = row.steps.last_mut().unwrap();
                step.reaped = Some(go::Exit::Code(2));
                step.product = None;
                step.stderr = b"private diagnostic".to_vec();
            }

            Ok(())
        };

        let mut driver = Synthetic {
            claim: consent.id().into(),
            change: Some(&fail),
            ..Default::default()
        };

        job.execute(&mut driver).unwrap();
        assert!(driver.closed);
        assert_eq!(driver.inputs.len(), if link { 0 } else { 17 });

        for _ in 0..2 {
            let view = home.lab.read().evaluator(None, Part::Checks);
            assert!(
                view.contains("INCOMPLETE") && view.contains("exit 2"),
                "{view}"
            );
            assert!(!view.contains("private diagnostic"));
            assert!(view.contains("cleanup settled"));

            if link {
                assert!(view.contains("17 trials unstarted"));
                assert!(view.contains("2 confirmed starts"));
            } else {
                assert!(view.contains("16/17") && view.contains("19 confirmed starts"));
            }
        }
    }
}

#[test]
fn synthetic_measurements_traverse_the_isolated_terms_and_recheck_installation() {
    // Use a disposable journal and inject both dependencies. No command
    // reaches the system runner, and this identity can never be installed.
    let home = walkthrough();
    let lab = &home.lab;
    let check = |_: &std::path::Path| Ok(selection());
    let screen = Preview::check(&lab.home, &lab.read(), check).unwrap();
    let consent = session::scripted_qualification(&lab.home, screen, &["4824821"])
        .0
        .unwrap();
    let consent = through_service(&consent);
    let b = consent.record.terms.boundary.as_ref().unwrap();

    let policy = |available| {
        Policy::installed(
            &lab.home,
            b.issued_ms,
            b.issued_tick,
            selection(),
            available,
        )
        .unwrap()
    };

    let lock = Arc::new(HomeLock::held(&lab.home));

    let admit = |p| {
        Job::claim(
            &lock,
            &consent,
            &"a".repeat(32),
            p,
            Signals::system().unwrap(),
        )
    };

    let before = lab.saved();
    assert!(admit(policy(|_| Err("removed"))).is_err());
    assert_eq!(lab.saved(), before);
    assert!(!storage::held(&lab.db()).unwrap());
    let job = admit(policy(check)).unwrap();
    let mut driver = Synthetic {
        claim: consent.id().to_owned(),
        ..Default::default()
    };
    job.execute(&mut driver).unwrap();
    assert_eq!(driver.inputs.len(), 17);
    assert_eq!(driver.attempts.len(), 18);
    assert!(driver.closed);
    drop(job);
    drop(lock);
    let copy = proof::copy(&home);
    let mut expected = None;

    for _ in 0..2 {
        let reading = reopen(copy.path(), &home.trust.preparation, consent.id()).unwrap();
        assert_eq!(
            reading.state.consent.terms.assignment.pins.mode,
            Mode::Isolated
        );
        assert!(reading.current && !reading.state.held());
        let Some(End::Published { bundle_sha256 }) = reading.state.end else {
            panic!("expected an offline bundle")
        };
        assert_eq!(
            expected.get_or_insert_with(|| bundle_sha256.clone()),
            &bundle_sha256
        );
        assert_eq!(driver.attempts.len(), 18);
    }
}
