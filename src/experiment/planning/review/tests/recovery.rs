//! Interleavings that cannot reliably be forced at a terminal.

use super::*;
use crate::experiment::planning::{Hold, reconcile, settle};

#[test]
fn an_r_edit_even_when_undone_invalidates_both_kinds_of_preview() {
    let lab = Lab::reviewed();
    let plan = lab.read();
    let decision = plan.confirm(Choice::Approve, false).unwrap();
    let question = lab.preview(Role::Ask, "Why?").unwrap();
    lab.edit_preference();
    lab.edit_preference();
    assert!(decision.commit(&lab.home).is_err());
    assert!(lab.admit(question).is_err());
    let historical = lab.read();
    assert!(matches!(
        historical.handoff(),
        Err(decision::Unavailable::Historical)
    ));
    assert!(historical.show_plan(None).contains("Compare orders."));
    assert_eq!(historical.tip, plan.tip);
}

#[test]
fn a_pending_change_and_a_competing_decision_invalidate_old_confirmations() {
    let lab = Lab::reviewed();
    let plan = lab.read();
    let approve = plan.confirm(Choice::Approve, true).unwrap();
    let a = lab.preview(Role::Change, CORRECTION).unwrap();
    let b = lab.preview(Role::Change, "A different change.").unwrap();
    let writer = lab.admit(a).unwrap();
    assert!(lab.read().confirm(Choice::Approve, false).is_err());
    assert!(approve.commit(&lab.home).is_err());
    assert!(lab.admit(b).is_err());
    finish(&writer, replacement(&plan)).unwrap();
    assert!(lab.read().confirm(Choice::Approve, false).is_err());
    let second = lab.assess();
    assert_eq!(second.number(), 2);
    let race = second.confirm(Choice::Approve, false).unwrap();
    let stale_change = lab.preview(Role::Change, "Change again.").unwrap();
    let id = lab.decide(Choice::Approve);
    assert!(race.commit(&lab.home).is_err());
    assert!(lab.admit(stale_change).is_err());
    let after = lab.read();
    assert_eq!(after.decisions.len(), 1);
    assert_eq!(after.handoff().unwrap().decision.id, id);

    let stale_withdrawal = after.confirm(Choice::Withdraw, false).unwrap();
    let stale_question = lab.preview(Role::Ask, "Why?").unwrap();
    lab.decide(Choice::Withdraw);
    let new_id = lab.decide(Choice::Approve);
    assert!(stale_withdrawal.commit(&lab.home).is_err());
    assert!(lab.admit(stale_question).is_err());
    assert_eq!(lab.read().handoff().unwrap().decision.id, new_id);
}

#[test]
fn losing_the_acknowledgement_cannot_repeat_the_decision_even_under_contention() {
    let lab = Lab::reviewed();
    let view = lab.read();
    let one = view.confirm(Choice::Approve, false).unwrap();
    let two = view.confirm(Choice::Approve, true).unwrap();
    let results = std::thread::scope(|scope| {
        let left = scope.spawn(|| one.commit(&lab.home));
        let right = scope.spawn(|| two.commit(&lab.home));
        [left.join().unwrap(), right.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let saved = lab.read();
    assert_eq!(saved.decisions.len(), 1);
    let receipt = saved.handoff().unwrap();
    assert_eq!(
        &receipt.decision.id,
        results.iter().find_map(|r| r.as_ref().ok()).unwrap()
    );
    assert_eq!(receipt.evaluator_review_required, results[1].is_ok());
}

#[test]
fn a_question_already_in_flight_cannot_restore_a_withdrawn_decision() {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    let job = lab.admit(lab.preview(Role::Ask, "Why?").unwrap()).unwrap();
    assert!(lab.read().handoff().is_ok());
    lab.decide(Choice::Withdraw);
    finish(&job, answer()).unwrap();
    assert!(matches!(
        lab.read().handoff(),
        Err(decision::Unavailable::Withdrawn)
    ));
}

#[test]
fn an_unsettled_turn_holds_the_same_slot_until_human_accounting() {
    let lab = Lab::new();
    let writer = lab
        .admit(lab.preview(Role::Change, CORRECTION).unwrap())
        .unwrap();
    let id = writer.id.clone();
    let late = replacement(&lab.read());
    assert_eq!(lab.read().unsettled(), Some(id.as_str()));
    let lock = HomeLock::held(&lab.home);
    assert!(settle(&lock, &id).is_err());
    let hold = reconcile(&lock).unwrap();
    assert_eq!(
        hold,
        Hold::Unsettled {
            draft: lab.draft.clone(),
            proposal: id.clone()
        }
    );
    assert_eq!(Some(hold), reconcile(&lock));
    assert!(finish(&writer, late.clone()).is_err());
    assert!(lab.preview(Role::Ask, "Why?").is_err());
    assert!(settle(&lock, "review-00000000000000000000000000000000").is_err());
    settle(&lock, &id).unwrap();
    assert!(settle(&lock, &id).is_err());
    assert!(finish(&writer, late).is_err());
    assert!(reconcile(&lock).is_none());
    assert!(
        lab.read()
            .history()
            .contains("unsettled call accounted for")
    );
    assert_eq!(lab.read().number(), 1);
    let next = lab.send(Role::Ask, "Really?", answer());
    assert_eq!(next.turns.len(), 2);
    assert!(next.turns[0].completion.is_none());
}

#[test]
fn a_damaged_slot_projection_cannot_release_an_unsettled_review() {
    for sql in [
        "UPDATE review_heads SET active=NULL",
        "DELETE FROM review_heads",
        "UPDATE review_events SET active=NULL",
        "UPDATE review_heads SET number=number+1,active=NULL",
    ] {
        let lab = Lab::new();
        let job = lab
            .admit(lab.preview(Role::Change, CORRECTION).unwrap())
            .unwrap();
        lab.db().execute_batch(sql).unwrap();
        let lock = HomeLock::held(&lab.home);
        assert!(
            matches!(reconcile(&lock), Some(Hold::Unreadable { .. })),
            "{sql}"
        );
        assert!(settle(&lock, &job.id).is_err());
        let view = lab.read();
        assert!(view.unsettled().is_none());
        assert!(view.handoff().is_err());
        assert!(view.confirm(Choice::Approve, true).is_err());
    }
}

#[test]
fn cancellation_timeout_and_draft_changes_keep_the_answer_as_evidence_only() {
    for case in ["cancel", "expire", "elapsed", "clock", "edit"] {
        let lab = Lab::new();
        let before = lab.read();
        let writer = lab
            .admit(lab.preview(Role::Change, CORRECTION).unwrap())
            .unwrap();
        let mut end = writer.deadline_ms - 1;
        let mut elapsed = 2;

        match case {
            "cancel" => writer.cancel().unwrap(),
            "expire" => end += 1,
            "elapsed" => elapsed = 12_000,
            "clock" => end = 0,
            _ => lab.edit_preference(),
        }

        writer
            .finish(response(replacement(&before)), elapsed, end, false)
            .unwrap();
        let saved = lab.read();
        assert_eq!(saved.number(), 1, "{case}");
        let t = &saved.turns[0];
        assert!(!t.held() && t.reply.is_none());
        assert!(t.completion.as_ref().unwrap().result.message.is_ok());
        assert!(finish(&writer, replacement(&before)).is_err());
        assert!(lab.read().handoff().is_err());
    }
}

#[test]
fn cancelling_a_settled_cancelled_or_lost_call_is_refused_without_damage() {
    let lab = Lab::new();
    let settled = lab.admit(lab.preview(Role::Ask, "Why?").unwrap()).unwrap();
    finish(&settled, answer()).unwrap();
    let refused = settled.cancel().unwrap_err().to_string();
    assert!(refused.contains("already settled"), "{refused}");
    assert!(!refused.contains("damaged"));
    let saved = lab.read();
    assert!(saved.problem.is_none());
    assert_eq!(saved.turns.len(), 1);
    assert!(saved.turns[0].reply.is_some() && saved.turns[0].mark.is_none());

    let writer = lab
        .admit(lab.preview(Role::Change, CORRECTION).unwrap())
        .unwrap();
    writer.cancel().unwrap();
    let repeated = writer.cancel().unwrap_err().to_string();
    assert!(repeated.contains("already recorded"), "{repeated}");
    finish(&writer, replacement(&lab.read())).unwrap();
    let after = lab.read();
    assert!(after.problem.is_none());
    assert_eq!(after.number(), 1);
    assert!(!after.turns[1].held() && after.turns[1].reply.is_none());

    let lost = lab
        .admit(lab.preview(Role::Ask, "Again?").unwrap())
        .unwrap();
    reconcile(&HomeLock::held(&lab.home)).unwrap();
    let unsettled = lost.cancel().unwrap_err().to_string();
    assert!(unsettled.contains("was lost"), "{unsettled}");
    assert_eq!(lab.read().unsettled(), Some(lost.id.as_str()));
}
