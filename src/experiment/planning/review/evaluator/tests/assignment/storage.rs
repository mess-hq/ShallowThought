//! Make a premature read of damaged data observable. SQLite returns
//! SQLITE_TOOBIG if a comparison materializes the oversized value.

use rusqlite::limits::Limit;

use super::*;

const OVERSIZED: i64 = 2 * 1024 * 1024;

#[test]
fn an_oversized_decision_cannot_hide_author_charges_or_be_repaired() {
    let lab = ordinary();
    lab.read().assign_checks(&lab.home).unwrap();
    let changed = lab
        .db()
        .execute(
            "UPDATE evaluator_assignments SET body=zeroblob(?)",
            [OVERSIZED],
        )
        .unwrap();
    assert_eq!(changed, 1);
    let database = lab.home.join("drafts.sqlite3");
    let bytes = fs::read(&database).unwrap();

    for _ in 0..2 {
        let view = lab.read();
        assert!(view.prepared());
        assert!(matches!(
            view.applicability(None).assigned(),
            Err(Obstacle::Evidence)
        ));
        assert!(
            view.evaluator(Some(1), Part::History)
                .contains("Potentially billed 1")
        );
        assert!(view.assign_checks(&lab.home).is_err());
        assert_eq!(counts(&lab), (1, 1, 1));
        assert_eq!(fs::read(&database).unwrap(), bytes);
    }
}

#[test]
fn a_second_proposal_checks_the_catalog_size_before_comparing_the_stored_bytes() {
    // Even an in-bounds copy of exactly the right size must match in full.
    for replacement in [Some(OVERSIZED), Some(catalog::fixture().len() as i64), None] {
        let mut lab = ordinary();
        lab.read().assign_checks(&lab.home).unwrap();
        let first = lab.proposal.clone();
        let plan = json!(&lab.read().revision(2).unwrap().plan);
        qualification::propose(&mut lab, plan.clone());
        qualification::approve(&lab, &plan);
        run(&lab, reply(&draft()));
        assert_ne!(first, lab.proposal);
        unassigned(&lab);
        assert_eq!(counts(&lab), (1, 1, 1));

        if let Some(size) = replacement {
            let changed = lab
                .db()
                .execute("UPDATE check_catalogs SET body=zeroblob(?)", [size])
                .unwrap();
            assert_eq!(changed, 1);
        }

        let database = lab.home.join("drafts.sqlite3");
        let bytes = fs::read(&database).unwrap();

        for _ in 0..2 {
            let mut db = lab.db();
            db.set_limit(Limit::SQLITE_LIMIT_LENGTH, catalog::LIMIT as i32)
                .unwrap();
            let view = lab.read();
            let result = view.assignment_request(&lab.home).unwrap().commit(&mut db);

            if replacement.is_some() {
                assert!(
                    matches!(&result, Err(Error::Invalid(reason)) if reason.contains("Cannot verify the saved catalog")),
                    "{result:?}"
                );
                assert_eq!(counts(&lab), (1, 1, 1));
                assert_eq!(fs::read(&database).unwrap(), bytes);
                unassigned(&lab);
            } else {
                result.unwrap();
                assert_eq!(counts(&lab), (2, 2, 1));
                assert!(lab.read().applicability(None).assigned().is_ok());
            }

            for proposal in [&first, &lab.proposal] {
                let review = Review::load(&lab.home, proposal).unwrap();
                assert!(
                    review
                        .evaluator(Some(1), Part::History)
                        .contains("Potentially billed 1")
                );
            }
        }
    }
}
