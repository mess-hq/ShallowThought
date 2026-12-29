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
    assert!(
        serde_json::to_value(&terms)
            .unwrap()
            .get("assignment_id")
            .is_none()
    );
    state.consent.sha256 = hash(terms).unwrap();
    let legacy = Confirmation::confirmed(terms.clone(), state.consent.sha256.clone());
    let claim = hash(&(&state.owner, state.admitted_ms, &state.consent.sha256)).unwrap();
    integrity::write_state(&home, &state);
    db.execute("UPDATE reservations SET claim_sha256=?", [&claim])
        .unwrap();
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
