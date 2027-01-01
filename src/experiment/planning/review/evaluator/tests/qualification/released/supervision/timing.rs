//! Independent owner times bind the entire qualification, before review
//! and on a disconnected copy. No guest or executable participates.

use super::*;

#[test]
fn the_owner_rejects_a_nonoverlapping_trial_that_precedes_its_intent() {
    let home = walkthrough();
    let (_lock, consent, job) = super::super::failures::ready(&home);
    let third = consent.record.terms.assignment.attempts().nth(2).unwrap();
    let accepted = Cell::new(false);

    let stage = |row: &mut go::Row| {
        if row.attempt == third {
            row.since_us = 3999;
        }

        Ok(())
    };

    let lose = |row: &mut go::Row| {
        if row.attempt == third {
            accepted.set(true);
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
    assert!(!accepted.get() && guard.closed);
    let copy = proof::copy(&home);
    let read = reopen(copy.path(), &home.trust.preparation, consent.id()).unwrap();
    let state = read.state;
    let previous = state.intents[1].progress.as_ref().unwrap();
    assert_eq!(
        previous.since_us + previous.latest_reading().unwrap().usage.wall_us,
        3200
    );
    assert_eq!(state.intents[2].interval.as_ref().unwrap().start_us, 4000);
    assert!(state.intents[2].progress.is_none() && state.held());
    assert!(matches!(
        state.end,
        Some(End::InvalidGuard { row: Some(_), .. })
    ));
}

#[test]
fn a_future_qualification_trial_cannot_establish_a_tested_draft() {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    let id = qualify(&home, &lock, false);

    let inspect = |path: &std::path::Path| {
        let review = Review::load(path, &lab.proposal).unwrap();
        Inspection::open(path, &review).is_ok()
    };

    assert!(inspect(&lab.home));
    let valid = State::load(&lab.db(), &home.trust.preparation, &id).unwrap();
    let bytes = serde_json::to_vec(&valid).unwrap();

    for change in [
        "future",
        "early",
        "missing",
        "no checkpoint",
        "after receipt",
        "backdated receipt",
    ] {
        let mut state: State = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state.intents.len(), 18);
        let last = state.intents.last_mut().unwrap();
        assert!(last.receipt.as_ref().unwrap().at_ms < 10_000);
        let timing = last.interval.as_mut().unwrap();

        match change {
            "future" => last.progress.as_mut().unwrap().since_us = 100_000_000,
            "early" => last.progress.as_mut().unwrap().since_us = timing.start_us - 1,
            "missing" => last.interval = None,
            "no checkpoint" => timing.checkpoint_us = None,
            "after receipt" => timing.checkpoint_us = Some(timing.receipt_us.unwrap() + 1),
            _ => timing.receipt_us = Some(timing.start_us),
        }

        integrity::write_state(&home, &state);
        let copy = proof::copy(&home);

        for path in [lab.home.as_path(), copy.path()] {
            assert!(!inspect(path), "review accepted {change}");
            assert!(
                reopen(path, &home.trust.preparation, &id).is_err(),
                "{change}"
            );
        }
    }
}

#[test]
fn historical_boundary_without_owner_intervals_replays_but_cannot_supply_review() {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    let id = qualify(&home, &lock, false);
    let mut state = State::load(&lab.db(), &home.trust.preparation, &id).unwrap();

    for intent in &mut state.intents {
        intent.interval = None;
    }

    state.consent.terms.purpose = "synthetic-sweep-qualification-v1".into();
    state.consent.sha256 = hash(&state.consent.terms).unwrap();
    let claim = hash(&(&state.owner, state.admitted_ms, &state.consent.sha256)).unwrap();
    integrity::write_state(&home, &state);
    assert_eq!(
        lab.db()
            .execute(
                "UPDATE reservations SET claim_sha256=? WHERE grant_id=?",
                (&claim, &id)
            )
            .unwrap(),
        18
    );
    let copy = proof::copy(&home);

    for path in [lab.home.as_path(), copy.path()] {
        let read = reopen(path, &home.trust.preparation, &id).unwrap();
        assert!(read.result.is_some() && !read.current && !read.state.held());
        let review = Review::load(path, &lab.proposal).unwrap();
        assert!(Inspection::open(path, &review).is_err());
    }

    // The historical prefix can precede a new, separately confirmed proposal.
    assert_ne!(disclosed(&home).confirm().id(), id);
}
