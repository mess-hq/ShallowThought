//! Resolve loss at the two disclosure boundaries and at settlement.
//! Each test uses a disposable private journal and no provider process.

use super::*;
use crate::experiment::{planning, service::HomeLock};

#[test]
fn losing_both_completions_cannot_turn_a_settled_pair_into_an_empty_reservation() {
    let lab = complete();
    let mut pair = lab.read().preparation(None).unwrap().clone();
    // The approval, admission, latest ID and both request hashes stay
    // intact. A self-consistent cancelled row must not permit another draft.
    pair.stop = Some(Stop::Cancelled);
    pair.attempt = None;
    pair.draft = None;
    pair.products = Some(Default::default());
    pair.check().unwrap();
    pair.belongs(&lab.read()).unwrap();
    let bytes = serde_json::to_vec(&pair).unwrap();
    lab.db()
        .execute(
            "UPDATE preparations SET body=?,sha256=? WHERE number=2",
            (&bytes, digest(&bytes)),
        )
        .unwrap();
    let damaged = lab.read();
    assert!(damaged.checks_action(false).is_err());
    assert!(damaged.preparation(None).is_none());
    assert!(damaged.preparation(Some(1)).is_some());
}

#[test]
fn an_offline_preview_survives_only_the_expected_owner_reconciliation() {
    for started in [false, true] {
        let lab = designed();

        if started {
            first(&lab, reply(&draft()));
        } else {
            admit(&lab, &permit(&lab, Stage::Both)).unwrap();
        }

        let stage = if started {
            Stage::Controls
        } else {
            Stage::Evaluator
        };

        let grant = permit(&lab, stage);
        let before = lab.saved();
        let pending = lab.read();
        assert_eq!(
            pending.checks_action(false).unwrap(),
            Action::Preview(stage)
        );
        assert_eq!(before, lab.saved());
        let owner = HomeLock::held(&lab.home);
        assert_eq!(planning::reconcile(&owner), None);
        let review = lab.read();
        let previous = review.preparation(None).unwrap();
        assert_eq!(previous.stop, Some(Stop::Interrupted));
        assert_eq!(previous.draft.is_some(), started);
        assert!(previous.second().is_none());
        let (mut journal, request) = admit(&lab, &grant).unwrap();
        begin(&mut journal);
        let response = if started { cases(&request) } else { draft() };
        settle(&mut journal, &request, reply(&response));
        assert!(idle(&lab.db()).unwrap());
        assert!(lab.read().prepared());
        assert!(admit(&lab, &grant).is_err());
    }
}

#[test]
fn a_lost_second_attempt_cannot_resend_or_overwrite_the_counted_draft() {
    let lab = designed();
    let (mut journal, request) = first(&lab, reply(&draft()));
    let expected = journal.record.draft.clone();
    start_second(&mut journal);
    let owner = HomeLock::held(&lab.home);
    let id = journal.record.inputs.id.clone();
    assert!(planning::reconcile(&owner).is_some());
    assert!(show(&lab, Stage::Controls).is_err());
    assert!(show(&lab, Stage::Both).is_err());
    assert!(planning::settle(&owner, "unknown").is_err());
    planning::settle(&owner, &id).unwrap();
    let late = journal.update(|r, _, loss| {
        let timing = Timing {
            elapsed_ms: 5,
            now: r.accepted_ms + 11,
            expired: false,
        };
        r.complete_at(1, &request, reply(&cases(&request)), timing, loss)
    });
    assert!(late.is_err());
    let review = lab.read();
    let pair = review.preparation(None).unwrap();
    assert_eq!(pair.draft, expected);
    assert!(pair.second().unwrap().completion.is_none());
    assert!(pair.products.as_ref().unwrap().receipts[1].is_none());
    assert_eq!(
        review.checks_action(false).unwrap(),
        Action::Preview(Stage::Controls)
    );
    assert!(review.check_prepare().is_err());
    assert!(review.prepared());
    let (mut retry, rebuilt) = admit(&lab, &permit(&lab, Stage::Controls)).unwrap();
    assert_eq!(hash(&request).unwrap(), hash(&rebuilt).unwrap());
    assert_eq!(request.schema, rebuilt.schema);
    begin(&mut retry);
    settle(&mut retry, &rebuilt, reply(&cases(&rebuilt)));
    let final_review = lab.read();
    assert_eq!(final_review.checks_action(false).unwrap(), Action::Read);
    assert_eq!(final_review.preparation(Some(2)).unwrap().draft, expected);
    assert!(final_review.preparation(Some(3)).unwrap().draft.is_none());
}

#[test]
fn identical_reapproval_never_counts_an_old_design_or_either_author() {
    let lab = designed();
    let (mut journal, request) = first(&lab, reply(&draft()));
    start_second(&mut journal);
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    assert_eq!(journal.observe_loss().unwrap(), Some(Loss::Reapproved));
    assert!(show(&lab, Stage::Design).is_err());
    finish_second(&mut journal, &request, reply(&cases(&request)));
    let review = lab.read();
    let pair = review.preparation(None).unwrap();
    assert!(pair.second().unwrap().late);
    assert!(pair.proposed().is_some());
    assert!(!review.prepared());
    let cases = review.evaluator(Some(2), Part::Controls);
    assert!(cases.contains("Historical only") && cases.contains("Private claim."));
    assert!(!review.evaluator(None, Part::Blind).contains("record-01"));
    assert_eq!(
        review.checks_action(false).unwrap(),
        Action::Preview(Stage::Design)
    );
    assert!(show(&lab, Stage::Both).is_err());
    let next = show(&lab, Stage::Design).unwrap();
    assert_ne!(next.basis.decision, pair.basis.decision);
    assert_eq!(next.basis.plan_sha256, pair.basis.plan_sha256);
}

#[test]
fn later_review_or_preference_changes_refuse_the_saved_code() {
    let lab = designed();
    let stale = permit(&lab, Stage::Both);
    lab.send(
        Role::Ask,
        "Why?",
        json!({"kind":"unknown","reason":"No observations."}),
    );
    assert!(admit(&lab, &stale).is_err());
    let new = permit(&lab, Stage::Both);
    assert_eq!(stale.inputs.stdin_sha256, new.inputs.stdin_sha256);
    assert_ne!(stale.grant, new.grant);
    // Simulate a selection changed away and then back to the same recipients.
    assert_eq!(
        lab.db()
            .execute(
                "UPDATE draft_agents SET revision=revision+2 WHERE draft=?",
                [&lab.draft]
            )
            .unwrap(),
        1
    );
    assert!(admit(&lab, &new).is_err());
    assert!(idle(&lab.db()).unwrap());
    assert_eq!(lab.read().preparations.list.len(), 1);
}

#[test]
fn edits_and_supersession_retire_every_dependent_record() {
    for edit in [true, false] {
        let lab = complete();
        let before = lab.read();
        let approval = before.handoff().unwrap();
        assert_eq!(before.dependents(&approval.decision.id).len(), 2);

        if edit {
            lab.edit_preference();
            lab.edit_preference();
        } else {
            let mut replacement = lab.propose(&lab.request(&lab.draft()).unwrap()).unwrap();
            replacement.record.stop = Some(Stop::Cancelled);
            replacement.save().unwrap();
        }

        let saved = lab.saved();
        let review = lab.read();
        assert!(!review.prepared());
        assert!(review.checks_action(false).is_err());
        assert!(review.check_prepare().is_err());

        for part in [
            Part::Checks,
            Part::Contract,
            Part::Source,
            Part::Controls,
            Part::Blind,
        ] {
            let view = review.evaluator(None, part);
            assert!(view.contains("Historical"), "{view}");
            assert!(view.contains("It can never be used again."), "{view}");
        }

        assert_eq!(saved, lab.saved());
    }
}
