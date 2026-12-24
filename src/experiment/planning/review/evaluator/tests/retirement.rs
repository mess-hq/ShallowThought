//! Retire an approval at each point of a preparation. The record always
//! survives and the old work never becomes current again.

use super::*;

fn assert_historical(lab: &Lab, reason: &str) {
    assert!(!lab.read().prepared());
    assert_first_is_historical(lab, reason);
}

fn assert_first_is_historical(lab: &Lab, reason: &str) {
    let review = lab.read();
    let view = review.evaluator(Some(1), Part::Summary);
    assert!(view.contains("Historical"), "{view}");
    assert!(view.contains(reason), "{view}");
    assert!(view.contains("It can never be used"), "{view}");
    assert!(
        review
            .evaluator(Some(1), Part::Source)
            .contains("é keeps its bytes")
    );
}

#[test]
fn a_changed_decision_draft_or_request_refuses_an_old_confirmation() {
    type Change = fn(&Lab);
    let changes: [Change; 4] = [
        |lab| {
            lab.decide(Choice::Withdraw);
        },
        |lab| {
            lab.decide(Choice::Withdraw);
            lab.decide(Choice::Approve);
        },
        |lab| lab.edit_preference(),
        |lab| {
            lab.edit_preference();
            lab.edit_preference();
        },
    ];

    for change in changes {
        let lab = approved();
        let job = granted(&lab);
        change(&lab);
        let before = lab.saved();
        assert!(admit(&lab, &job).is_err());
        assert_eq!(lab.saved(), before);
        assert!(idle(&lab.db()).unwrap());
    }
}

#[test]
fn reapproving_identical_bytes_never_revives_a_draft() {
    let lab = approved();
    let first = lab.read().handoff().unwrap().decision.id.clone();
    let id = run(&lab, reply(&draft()));
    let review = lab.read();
    let withdrawal = review.confirm(Choice::Withdraw, false).unwrap();
    let prompt = review.decision_prompt(&withdrawal);
    assert!(prompt.contains(&format!("Draft 1 · {id}")), "{prompt}");
    assert!(prompt.contains("even if you approve this same plan again"));
    withdrawal.commit(&lab.home).unwrap();
    assert_historical(&lab, "its approval was withdrawn");
    assert!(lab.read().check_prepare().is_err());

    lab.decide(Choice::Approve);
    assert_historical(&lab, "a later decision replaced it");
    assert!(lab.read().retired_work(&first).unwrap().contains(&id));
    run(&lab, reply(&draft()));
    let review = lab.read();
    assert!(review.prepared());
    let [old, new] = &review.preparations.list[..] else {
        panic!("two preparations");
    };
    assert_ne!(old.basis.decision, new.basis.decision);
    assert_eq!(old.basis.plan_sha256, new.basis.plan_sha256);
    let digests = |r: &Record| r.draft.clone().unwrap();
    assert_eq!(digests(old).source_sha256, digests(new).source_sha256);
    assert_ne!(
        digests(old).submission_sha256,
        digests(new).submission_sha256
    );
    assert_first_is_historical(&lab, "a later decision replaced it");
}

#[test]
fn an_edit_or_a_failed_newer_request_retires_a_draft_for_good() {
    let edited = approved();
    let id = run(&edited, reply(&draft()));
    let standing = super::super::super::Standing::load(&edited.home, &edited.draft).unwrap();
    let super::super::super::Standing::Approved(receipt) = standing else {
        panic!("approved");
    };
    assert!(receipt.to_string().contains(&id), "{receipt}");
    edited.edit_preference();
    assert_historical(&edited, "the draft was edited");
    edited.edit_preference();
    assert_historical(&edited, "the draft was edited");

    let replaced = approved();
    run(&replaced, reply(&draft()));
    let job = replaced.request(&replaced.draft()).unwrap();
    let mut newer = replaced.propose(&job).unwrap();
    assert_historical(&replaced, "newer planning request");
    newer.record.stop = Some(Stop::Cancelled);
    newer.save().unwrap();
    assert_historical(&replaced, "newer planning request");

    // Losing the newer request leaves the latest one unknown, not older.
    replaced
        .db()
        .execute("DELETE FROM proposals WHERE number=2", [])
        .unwrap();
    assert_historical(&replaced, "cannot be confirmed");
}

#[test]
fn questions_and_settings_leave_a_settled_draft_current() {
    let lab = approved();
    run(&lab, reply(&draft()));
    let before = lab.read().evaluator(None, Part::Source);
    lab.send(
        Role::Ask,
        "Why?",
        json!({"kind":"unknown","reason":"No observations."}),
    );
    fs::write(lab.home.join("environment.toml"), "not settings").unwrap();
    assert!(lab.read().prepared());
    assert_eq!(lab.read().evaluator(None, Part::Source), before);
}

#[test]
fn a_withdrawal_during_the_call_keeps_the_late_reply_as_history() {
    let lab = approved();
    let (mut journal, request) = admit(&lab, &granted(&lab)).unwrap();
    begin(&mut journal);
    assert_eq!(journal.observe_loss().unwrap(), None);
    let id = lab.decide(Choice::Withdraw);
    assert_eq!(journal.observe_loss().unwrap(), Some(Loss::Withdrawn));

    // Withdrawal does not free the slot. The call may still be running.
    assert!(!idle(&lab.db()).unwrap());
    assert!(lab.read().check_turn(Role::Ask).is_err());
    lab.decide(Choice::Approve);
    assert!(preview(&lab).is_err());
    settle(&mut journal, &request, reply(&draft()));
    assert!(idle(&lab.db()).unwrap());
    assert_historical(&lab, "a later decision replaced it");
    assert_eq!(journal.record.retired.unwrap().reason, Loss::Reapproved);
    assert!(!journal.record.counted());
    assert_eq!(journal.record.exposure(), Exposure::Possible);
    let history = lab.read().history();
    assert!(history.contains("replied after the call was stopped. Not counted"));
    assert!(history.contains("Potentially billed 1"));
    assert!(history.contains(&id));
    assert!(lab.read().check_prepare().is_ok());
}

#[test]
fn retiring_queued_work_closes_dispatch_and_frees_the_slot() {
    let lab = approved();
    let (mut journal, _) = admit(&lab, &granted(&lab)).unwrap();
    lab.decide(Choice::Withdraw);
    journal
        .update(|record, _, loss| record.retire(loss.unwrap(), record.accepted_ms))
        .unwrap();
    assert!(idle(&lab.db()).unwrap());
    let now = journal.record.accepted_ms;
    assert!(journal.update(|r, _, _| r.begin(now)).is_err());
    let view = lab.read().evaluator(None, Part::Summary);
    assert!(view.contains("stopped before an agent started"), "{view}");
    assert!(lab.read().history().contains("Potentially billed 0"));
}
