//! Inject failures at the durable owner handoff, without a guest.

use super::*;

fn confirm(home: &Home) -> Confirmation {
    ask(home, &["4824821"]).0.unwrap()
}

pub(super) fn ready(home: &Home) -> (Arc<HomeLock>, Confirmation, Job) {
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
        clock: Some(job.clock()),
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
        clock: Some(job.clock()),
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

    let trials: Vec<_> = consent.record.terms.assignment.attempts().skip(1).collect();

    let loss = |row: &mut go::Row| {
        if row.attempt == trials[0] {
            row.steps[0].stdout = b"{".to_vec();
        } else if row.attempt == trials[1] {
            let step = &mut row.steps[0];
            step.stdout.resize(4096, b' ');
            step.truncated = true;
            step.stdout_discarded = 1;
            step.capture = Some(go::Capture::FinalDrain);
            row.stop = Some(go::Stop::Output);
        } else if row.attempt == last {
            return Err(go::Error::Lost);
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().into(),
        clock: Some(job.clock()),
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
            view.contains("Failed a control before interruption · trial 1 · reply violated the declared format")
                && view.contains("Incomplete before interruption · trial 2 · capture incomplete"),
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
            clock: Some(job.clock()),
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
