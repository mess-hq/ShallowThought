//! Local decisions in disposable homes. These tests can run with networking
//! and child creation denied, including the two-terminal race.

use std::os::unix::fs::symlink;
use std::sync::{
    Arc, Barrier,
    atomic::{AtomicBool, Ordering},
};
use std::thread;

use super::super::assignment::Obstacle;
use super::*;
use crate::experiment::reviewed_controls::catalog;

fn ordinary() -> Lab {
    let lab = binding::reversal();
    run(&lab, reply(&draft()));
    fs::write(lab.home.join(catalog::FILE), catalog::fixture()).unwrap();
    assert!(lab.read().assignable_draft().is_some());
    lab
}

fn counts(lab: &Lab) -> (i64, i64, i64) {
    lab.db()
        .query_row(
            "SELECT (SELECT count(*) FROM evaluator_assignments),
                (SELECT count(*) FROM assignment_links),
                (SELECT count(*) FROM check_catalogs)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn unassigned(lab: &Lab) {
    let review = lab.read();
    assert!(review.assignable_draft().is_some());
    assert!(matches!(
        review.applicability(None).assigned(),
        Err(Obstacle::Unassigned)
    ));
    assert!(
        review
            .evaluator(None, Part::Checks)
            .contains("Type assign checks")
    );
}

#[test]
fn reject_missing_unbounded_or_unreviewed_bytes_without_private_diagnostics() {
    let lab = ordinary();
    let before = lab.saved();
    let file = lab.home.join(catalog::FILE);
    let notice = |lab: &Lab| lab.read().assign_checks(&lab.home).unwrap_err().to_string();
    let correct = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let missing = notice(&lab);
    assert!(missing.contains("Install the reviewed"));
    assert!(!missing.contains(lab.home.to_str().unwrap()));
    symlink(lab.home.join("elsewhere"), &file).unwrap();
    fs::write(lab.home.join("elsewhere"), &correct).unwrap();
    assert_eq!(notice(&lab), missing);
    fs::remove_file(&file).unwrap();

    for bad in [
        b"private-marker".to_vec(),
        vec![b'x'; catalog::LIMIT + 1],
        correct[..400].into(),
    ] {
        fs::write(&file, &bad).unwrap();
        fs::write(lab.home.join("checks-v1.sha256"), digest(&bad)).unwrap();
        assert_eq!(notice(&lab), missing);
        unassigned(&lab);
        assert_eq!(lab.saved(), before);
    }

    fs::write(&file, correct).unwrap();
    let review = lab.read();
    let request = review.assignment_request(&lab.home).unwrap();
    // No transaction held while waiting. A changed path must not replace
    // the verified snapshot (including the bytes saved for replay).
    fs::write(&file, b"other").unwrap();
    request.commit(&mut lab.db()).unwrap();
    assert_eq!(counts(&lab), (1, 1, 1));
    assert!(lab.read().applicability(None).assigned().is_ok());
}

#[test]
fn interleaved_withdrawal_and_identical_source_replacement_cannot_redirect_the_request() {
    let lab = ordinary();
    let before = lab.read();
    let first = before.assignment_request(&lab.home).unwrap();
    let second = before.assignment_request(&lab.home).unwrap();
    lab.decide(Choice::Withdraw);
    assert!(first.commit(&mut lab.db()).is_err());
    lab.decide(Choice::Approve);
    run(&lab, reply(&draft()));
    let after = lab.saved();
    assert!(second.commit(&mut lab.db()).is_err());
    assert!(before.assign_checks(&lab.home).is_err());
    assert_eq!(after, lab.saved());
    unassigned(&lab);
    let current = lab.read();
    let old = current.preparation(Some(1)).unwrap();
    let latest = current.preparation(None).unwrap();
    assert_eq!(old.basis.plan_sha256, latest.basis.plan_sha256);
    assert_ne!(old.basis.decision, latest.basis.decision);
    assert_eq!(
        old.draft.as_ref().unwrap().source_sha256,
        latest.draft.as_ref().unwrap().source_sha256
    );
    assert_eq!(current.assign_checks(&lab.home).unwrap(), 2);
    assert_eq!(counts(&lab), (1, 1, 1));
    assert!(lab.read().applicability(Some(1)).recorded.is_none());
}

#[test]
fn concurrent_identical_requests_and_lost_acknowledgment_commit_once() {
    let lab = ordinary();
    let before = lab.read();
    let first = before.assignment_request(&lab.home).unwrap();
    let second = before.assignment_request(&lab.home).unwrap();
    let gate = Barrier::new(2);
    let mut a = lab.db();
    let mut b = lab.db();
    thread::scope(|scope| {
        let left = scope.spawn(|| {
            gate.wait();
            first.commit(&mut a).unwrap();
        });
        gate.wait();
        second.commit(&mut b).unwrap();
        left.join().unwrap();
    });
    fs::remove_file(lab.home.join(catalog::FILE)).unwrap();
    let saved = lab.saved();
    let database = lab.home.join("drafts.sqlite3");
    let bytes = fs::read(&database).unwrap();
    // Even a terminal still holding the original, unassigned view recovers.
    before.assign_checks(&lab.home).unwrap();

    for _ in 0..2 {
        let reopened = lab.read();
        assert!(reopened.assignable_draft().is_none());
        assert_eq!(reopened.assign_checks(&lab.home).unwrap(), 1);
        assert!(reopened.applicability(None).assigned().is_ok());
        assert_eq!(counts(&lab), (1, 1, 1));
        assert!(idle(&lab.db()).unwrap());
        assert_eq!(lab.saved(), saved);
        assert_eq!(fs::read(&database).unwrap(), bytes);
    }
}

#[test]
fn abort_at_commit_leaves_no_decision_or_migration() {
    let lab = ordinary();
    let saved = lab.saved();
    let mut db = lab.db();
    let observed = Arc::new(AtomicBool::new(false));
    let reached = observed.clone();
    db.commit_hook(Some(move || {
        reached.store(true, Ordering::SeqCst);
        true
    }))
    .unwrap();
    assert!(
        lab.read()
            .assignment_request(&lab.home)
            .unwrap()
            .commit(&mut db)
            .is_err()
    );
    assert!(observed.load(Ordering::SeqCst));
    drop(db);

    for _ in 0..2 {
        unassigned(&lab);
        assert_eq!(lab.saved(), saved);
    }

    lab.read().assign_checks(&lab.home).unwrap();
    assert_eq!(counts(&lab), (1, 1, 1));
}

#[test]
fn an_incompatible_policy_blocks_issue_and_keeps_the_recorded_identity() {
    let lab = ordinary();
    let before = lab.saved();
    let unbound = lab.read();
    let unsupported = unbound.under_policy(None, 2);
    assert!(unsupported.recorded.is_none());
    assert!(matches!(unsupported.target, Err(Obstacle::Policy)));
    assert!(matches!(unsupported.assigned(), Err(Obstacle::Policy)));
    assert_eq!(lab.saved(), before);

    lab.read().assign_checks(&lab.home).unwrap();
    let saved = lab.saved();
    let view = lab.read();
    let current = view.applicability(None).assigned().unwrap();
    let later = view.under_policy(Some(1), current.policy + 1);
    assert_eq!(later.recorded.unwrap().id, current.id);
    assert!(matches!(later.assigned(), Err(Obstacle::Policy)));
    assert_eq!(lab.saved(), saved);
}

#[test]
fn an_oversized_decision_cannot_hide_author_charges_or_be_repaired() {
    let lab = ordinary();
    lab.read().assign_checks(&lab.home).unwrap();
    let changed = lab
        .db()
        .execute(
            "UPDATE evaluator_assignments SET body=zeroblob(2097152)",
            [],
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
fn missing_newest_evidence_keeps_only_verified_numbered_history() {
    for damage in [
        "UPDATE evaluator_assignments SET body=x'00' WHERE number=2",
        "DELETE FROM preparations WHERE number=2",
    ] {
        let lab = ordinary();
        lab.read().assign_checks(&lab.home).unwrap();
        let id = lab
            .read()
            .applicability(None)
            .assigned()
            .unwrap()
            .id
            .clone();
        lab.decide(Choice::Withdraw);
        lab.decide(Choice::Approve);
        run(&lab, reply(&draft()));
        unassigned(&lab);
        lab.read().assign_checks(&lab.home).unwrap();
        assert_eq!(counts(&lab), (2, 2, 1));
        assert_eq!(lab.db().execute(damage, []).unwrap(), 1);
        let saved = lab.saved();

        for _ in 0..2 {
            let review = lab.read();
            let earlier = review.applicability(Some(1));
            assert_eq!(earlier.recorded.unwrap().id, id);
            assert!(earlier.assigned().is_err());
            let history = review.evaluator(Some(1), Part::History);
            assert!(history.contains(&id) && history.contains("Historical"));
            assert!(review.applicability(None).assigned().is_err());
            assert!(
                !review
                    .evaluator(None, Part::Checks)
                    .contains("Assigned     ")
            );
            assert!(review.assign_checks(&lab.home).is_err());
            assert_eq!(lab.saved(), saved);
        }
    }
}

#[test]
fn losing_the_second_link_before_commit_does_not_publish_a_partial_assignment() {
    let lab = ordinary();
    lab.read().assign_checks(&lab.home).unwrap();
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    run(&lab, reply(&draft()));
    lab.db().execute_batch(
        "CREATE TRIGGER omit_link BEFORE INSERT ON assignment_links BEGIN SELECT RAISE(IGNORE); END;"
    ).unwrap();
    let saved = lab.saved();
    assert!(lab.read().assign_checks(&lab.home).is_err());

    for _ in 0..2 {
        unassigned(&lab);
        assert_eq!(counts(&lab), (1, 1, 1));
        assert_eq!(lab.saved(), saved);
    }
}

#[test]
fn rehashed_reply_metadata_with_identical_source_does_not_inherit_a_decision() {
    let lab = ordinary();
    let old = lab.read();
    let request = old.assignment_request(&lab.home).unwrap();
    old.assign_checks(&lab.home).unwrap();
    let original = old.preparation(None).unwrap();
    let mut record = original.clone();
    let mut other = draft();
    other["checks"] = json!("A different claim about the same source.");
    record
        .attempt
        .as_mut()
        .unwrap()
        .completion
        .as_mut()
        .unwrap()
        .message = Ok(wrapped(&other));
    let new_digest = record.submission_digest().unwrap();
    assert_ne!(
        new_digest,
        original.draft.as_ref().unwrap().submission_sha256
    );
    record.draft.as_mut().unwrap().submission_sha256 = new_digest;
    record.belongs(&old).unwrap();
    let body = serde_json::to_vec(&record).unwrap();
    lab.db()
        .execute(
            "UPDATE preparations SET body=?,sha256=?",
            (&body, digest(&body)),
        )
        .unwrap();
    let saved = lab.saved();
    assert!(request.commit(&mut lab.db()).is_err());

    for _ in 0..2 {
        let review = lab.read();
        assert!(review.prepared());
        assert!(matches!(
            review.applicability(None).assigned(),
            Err(Obstacle::Evidence)
        ));
        assert!(review.assign_checks(&lab.home).is_err());
        assert_eq!(saved, lab.saved());
    }
}

#[test]
fn no_assignment_for_generic_missing_failed_held_or_late_work() {
    let generic = approved();
    run(&generic, reply(&draft()));
    assert!(matches!(
        generic.read().applicability(None).target,
        Err(Obstacle::Generic)
    ));
    let lab = binding::reversal();
    fs::write(lab.home.join(catalog::FILE), catalog::fixture()).unwrap();

    let refused = |why| {
        let before = lab.saved();
        let saved = lab.read();
        assert_eq!(saved.applicability(None).target.err(), Some(why));
        assert!(saved.assign_checks(&lab.home).is_err());
        assert_eq!(lab.saved(), before);
    };

    refused(Obstacle::Missing);
    run(&lab, failed());
    refused(Obstacle::NoDraft);
    let (mut journal, request) = admit(&lab, &granted(&lab)).unwrap();
    begin(&mut journal);
    refused(Obstacle::Unsettled);
    assert!(!idle(&lab.db()).unwrap());
    let late = Timing {
        elapsed_ms: 1,
        now: journal.record.deadline_ms + 1,
        expired: true,
    };
    journal
        .update(|r, _, loss| r.complete(&request, reply(&draft()), late, loss))
        .unwrap();
    assert!(journal.record.draft.is_some() && !journal.record.counted());
    refused(Obstacle::NoDraft);
    assert!(idle(&lab.db()).unwrap());

    let (mut abandoned, _) = admit(&lab, &granted(&lab)).unwrap();
    begin(&mut abandoned);
    abandoned
        .update(|r, _, _| {
            r.stop = Some(Stop::Uncertain);
            Ok(())
        })
        .unwrap();
    refused(Obstacle::Unsettled);
    assert!(!idle(&lab.db()).unwrap());
}
