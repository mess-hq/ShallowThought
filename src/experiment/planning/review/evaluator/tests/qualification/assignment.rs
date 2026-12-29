//! Having the runner, scripts and all the old receipts still does not
//! establish a current assignment. A damaged link cannot unspend a grant.

use super::*;

#[test]
fn removal_or_substitution_stops_fresh_grants_but_keeps_spent_evidence() {
    let other = Home::new(ENDPOINTS);
    let (foreign_id, foreign_body): (String, Vec<u8>) = other
        .lab
        .db()
        .query_row("SELECT id,body FROM evaluator_assignments", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();

    for fault in ["removed", "substituted", "lost link", "damaged catalog"] {
        let home = Home::new(CORRECTED);
        let owner = home.owner();
        let spent = home.consent();
        let ticket = owner.admit(&spent).unwrap();
        let mut double = simulated_runner();
        owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();
        let next = home.consent();
        let db = home.lab.db();

        match fault {
            "removed" => db.execute("DELETE FROM evaluator_assignments", []).unwrap(),
            "substituted" => {
                db.execute(
                    "UPDATE evaluator_assignments SET id=?,body=?",
                    (&foreign_id, &foreign_body),
                )
                .unwrap();
                db.execute("UPDATE assignment_links SET id=?", [&foreign_id])
                    .unwrap()
            }
            "lost link" => db.execute("DELETE FROM assignment_links", []).unwrap(),
            _ => db
                .execute("UPDATE check_catalogs SET body=x'00'", [])
                .unwrap(),
        };

        let saved = home.lab.saved();

        for _ in 0..2 {
            let view = home.lab.read();
            assert!(matches!(
                view.applicability(None).assigned(),
                Err(Obstacle::Evidence)
            ));
            assert!(view.assign_checks(&home.lab.home).is_err());
            assert!(matches!(
                home.preview(),
                Err(Failure::Blocked(Obstacle::Evidence))
            ));
            assert!(matches!(
                owner.admit(&next),
                Err(Failure::Blocked(Obstacle::Evidence))
            ));
            assert!(owner.admit(&spent).is_err());
            let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
            assert!(!read.current && read.result.is_some());
            assert_eq!(read.state.consent, spent.record);
            assert_eq!(home.counts(), (1, 6, 0));
            assert_eq!(double.calls.len(), 6);
            assert_eq!(home.lab.saved(), saved);
        }
    }
}

#[test]
fn a_spent_v1_simulation_replays_without_an_assignment_and_cannot_be_reissued() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let ticket = integrity::settled(&home, &owner, &mut double);
    let db = home.lab.db();
    let mut state = State::load(&db, &ticket.preparation, &ticket.id).unwrap();
    let terms = &mut state.consent.terms;
    terms.purpose = "simulated-qualification-v1".into();
    terms.assignment_id = None;
    terms.budget.stdout = None;
    assert!(
        serde_json::to_value(&terms)
            .unwrap()
            .get("assignment_id")
            .is_none()
    );
    assert!(
        serde_json::to_value(&terms.budget)
            .unwrap()
            .get("stdout")
            .is_none()
    );
    save_claim(&home, &mut state);
    let legacy = Confirmation::confirmed(state.consent.terms.clone(), state.consent.sha256.clone());
    db.execute_batch(
        "DROP TABLE assignment_links; DROP TABLE evaluator_assignments; DROP TABLE check_catalogs;",
    )
    .unwrap();
    let before = home.lab.saved();

    for _ in 0..2 {
        let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert!(read.result.is_some() && !read.current);
        assert_eq!(read.state.consent, legacy.record);
        assert!(matches!(
            home.preview(),
            Err(Failure::Blocked(Obstacle::Unassigned))
        ));
        assert!(owner.admit(&legacy).is_err());
        assert_eq!(home.lab.saved(), before);
    }

    std::fs::write(home.lab.home.join(catalog::FILE), catalog::fixture()).unwrap();
    home.lab.read().assign_checks(&home.lab.home).unwrap();
    assert!(home.preview().unwrap().assignment_id.is_some());
    assert!(owner.admit(&legacy).is_err());
    assert_eq!(home.counts(), (1, 6, 0));
    assert_eq!(double.calls.len(), 6);
}

// Model a spent v2 grant in a disposable journal. The original five clean
// replies really fit 256 bytes, even though a fresh preview must refuse it.
#[test]
fn v2_replays_under_its_original_limit_and_cannot_supply_fresh_authority() {
    use crate::experiment::execution::{Phase, Record as Capture};

    let mut home = Home::new(CORRECTED);
    let mut double = simulated_runner();
    let ticket = integrity::settled(&home, &home.owner(), &mut double);
    let db = home.lab.db();
    let mut state = State::load(&db, &ticket.preparation, &ticket.id).unwrap();
    let terms = &mut state.consent.terms;
    terms.purpose = "simulated-qualification-v2".into();
    terms.budget.stdout = None;
    assert!(
        serde_json::to_value(&terms.budget)
            .unwrap()
            .get("stdout")
            .is_none()
    );
    let original = serde_json::to_string(&terms.assignment).unwrap();
    let limit = std::num::NonZeroU64::new(256).unwrap();
    terms.assignment.pins.run.stdout_bytes = limit;
    state.manifest = state.manifest.replacen(
        &original,
        &serde_json::to_string(&terms.assignment).unwrap(),
        1,
    );
    terms.manifest_sha256 = digest(state.manifest.as_bytes());
    let frozen = controls::Evidence::from_frozen(&state.manifest).unwrap();
    let mut intents = state.intents.iter_mut();
    let (bundle, _) = frozen
        .submit(&mut controls::Ledger::default(), |request, _| {
            let intent = intents.next().unwrap();
            assert_eq!(intent.attempt, request.attempt);
            let receipt = intent.receipt.as_mut().unwrap();
            let mut capture = Capture::decode(receipt.raw.as_bytes()).unwrap();

            if capture.phase == Phase::Run {
                capture.limits.stdout_bytes = limit;
                receipt.raw = serde_json::to_string(&capture).unwrap();
            }

            Ok::<_, controls::Error>(receipt.raw.as_bytes().to_vec())
        })
        .unwrap();
    state.end = Some(End::Published {
        bundle_sha256: digest(&bundle),
    });
    db.execute("UPDATE simulations SET bundle=?", [&bundle])
        .unwrap();
    save_claim(&home, &mut state);
    let legacy = Confirmation::confirmed(state.consent.terms.clone(), state.consent.sha256.clone());
    let saved = home.lab.saved();
    home.trust.policy.as_mut().unwrap().pins.run.stdout_bytes = limit;
    let cold = proof::copy(&home);

    for _ in 0..2 {
        let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
        assert_eq!(read.state.consent, legacy.record);
        assert!(read.report().contains("5/5 · PASSED"));
        assert!(matches!(
            home.preview(),
            Err(Failure::Blocked(Obstacle::Output { effective: 256, .. }))
        ));
    }

    home.trust.policy.as_mut().unwrap().pins = double::pins();
    let next = home.preview().unwrap();
    assert_eq!(next.previous, Some(hash(&state).unwrap()));
    assert_eq!(next.purpose, "simulated-qualification-v3");
    assert!(home.owner().admit(&legacy).is_err());
    assert_eq!(home.lab.saved(), saved);
    assert_eq!(home.counts(), (1, 6, 0));
    assert_eq!(double.calls.len(), 6);
}

#[test]
fn a_rehashed_stdout_budget_must_still_match_the_frozen_inputs() {
    let home = Home::new(CORRECTED);
    let mut double = simulated_runner();
    let ticket = integrity::settled(&home, &home.owner(), &mut double);
    let db = home.lab.db();
    let mut state = State::load(&db, &ticket.preparation, &ticket.id).unwrap();
    state.consent.terms.budget.stdout.as_mut().unwrap().required -= 1;
    save_claim(&home, &mut state);
    let cold = proof::copy(&home);

    for _ in 0..2 {
        assert!(matches!(
            reopen(cold.path(), &ticket.preparation, &ticket.id),
            Err(Failure::Refused("manifest does not match preview"))
        ));
        assert!(home.preview().is_err());
        assert_eq!(home.counts(), (1, 6, 0));
        assert_eq!(double.calls.len(), 6);
    }
}

fn save_claim(home: &Home, state: &mut State) {
    state.consent.sha256 = hash(&state.consent.terms).unwrap();
    let claim = hash(&(&state.owner, state.admitted_ms, &state.consent.sha256)).unwrap();
    integrity::write_state(home, state);
    assert_eq!(
        home.lab
            .db()
            .execute("UPDATE reservations SET claim_sha256=?", [&claim])
            .unwrap(),
        6
    );
}
