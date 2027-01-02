//! Lost, cancelled and damaged rounds. An open intent may have been billed,
//! so it holds the shared slot until a person accounts for it.

use super::*;
use crate::experiment::planning::{self, Hold};

fn asked(answer: &str) -> (Lab, Journal, Request) {
    let lab = pooled();
    let job = preview(&lab, answer).unwrap().grant().unwrap();
    let (journal, request) = admit(&lab, &job).unwrap();
    (lab, journal, request)
}

#[test]
fn a_lost_owner_keeps_valid_answers_and_never_starts_the_queue() {
    let (lab, mut journal, request) = asked("all");
    begin(&mut journal, 0);
    begin(&mut journal, 1);
    settle(
        &mut journal,
        &request,
        1,
        reply(hypothesis("From the end.")),
    );
    let id = journal.record.inputs.id.clone();
    planning::questions::check_provider_successor(&lab.home, &lab.proposal, &id);
    let owner = HomeLock::held(&lab.home);
    let hold = planning::reconcile(&owner).unwrap();
    assert_eq!(
        hold,
        Hold::Unsettled {
            draft: lab.draft.clone(),
            proposal: id.clone()
        }
    );
    assert!(hold.to_string().contains("unsettled perspectives call"));

    let review = lab.read();
    assert_eq!(review.unsettled(), Some(id.as_str()));
    let shown = review.perspectives(1);
    assert!(shown.contains("From the end."));
    assert!(shown.contains("first · owner lost or cleanup uncertain"));
    assert!(shown.contains("third · not started"));
    assert!(shown.contains("1 of 3 replies · incomplete coverage · cause unresolved"));
    assert!(shown.contains("Potentially billed 2 · stopped before sending 0 · not started 1"));
    assert!(shown.contains("Elapsed time, observed model and usage unknown"));

    // The old owner's late reply and queued agent both come too late.
    let late = journal.record.accepted_ms + 5;
    assert!(
        journal
            .update(|r| r.complete(0, &request, failed(), 5, late, false))
            .is_err()
    );
    assert!(journal.update(|r| r.begin(2, late)).is_err());
    assert!(review.check_round().is_err());
    assert_eq!(planning::reconcile(&owner), Some(hold));

    assert!(planning::settle(&owner, "round-other").is_err());
    planning::settle(&owner, &id).unwrap();
    assert!(planning::settle(&owner, &id).is_err());
    assert_eq!(planning::reconcile(&owner), None);
    let review = lab.read();
    assert!(review.unsettled().is_none());
    assert!(review.perspectives(1).contains("From the end."));
    assert!(review.perspectives(1).contains("first · accounted for"));
    assert!(review.check_round().is_ok());
}

#[test]
fn a_gap_before_the_active_round_preserves_only_its_call_accounting() {
    let (lab, mut first, request) = asked("1");
    begin(&mut first, 0);
    settle(&mut first, &request, 0, failed());
    let job = preview(&lab, "all").unwrap().grant().unwrap();
    let (mut second, request) = admit(&lab, &job).unwrap();
    begin(&mut second, 0);
    begin(&mut second, 1);
    settle(&mut second, &request, 1, reply(hypothesis("Withheld.")));
    let id = &second.record.inputs.id;
    let owner = HomeLock::held(&lab.home);
    lab.db()
        .execute("DELETE FROM rounds WHERE number=1", [])
        .unwrap();
    assert!(matches!(
        planning::reconcile(&owner),
        Some(Hold::Unsettled { .. })
    ));

    for accounted in [false, true] {
        if accounted {
            planning::settle(&owner, id).unwrap();
        }

        let path = lab.home.join("drafts.sqlite3");
        let before = fs::read(&path).unwrap();
        let review = lab.read();
        let history = review.history();
        assert_eq!(review.unsettled(), (!accounted).then_some(id.as_str()));
        assert!(history.contains("damaged perspectives record"));
        assert!(history.contains("Call accounting only") && history.contains(id));
        assert!(history.contains("Potentially billed 2") && history.contains("not started 1"));
        assert!(history.contains("Elapsed time, observed model and usage unknown"));
        assert_eq!(
            history.contains("accounted for. Its result and cost stay unknown"),
            accounted
        );
        assert!(!history.contains("Withheld."));
        assert!(review.check_round().is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }

    lab.db()
        .execute("UPDATE rounds SET sha256='damaged'", [])
        .unwrap();
    assert!(!lab.read().history().contains(id));
}

#[test]
fn an_owner_lost_before_any_intent_owes_nothing() {
    let (lab, journal, _) = asked("1 2");
    assert!(!idle(&lab.db()).unwrap());
    assert_eq!(planning::reconcile(&HomeLock::held(&lab.home)), None);
    assert!(idle(&lab.db()).unwrap());
    let shown = lab.read().perspectives(1);
    assert!(shown.contains("0 of 2 replies · incomplete coverage · interrupted"));
    assert!(shown.contains("Potentially billed 0 · stopped before sending 0 · not started 2"));
    assert!(journal.record.held());
}

#[test]
fn one_slot_serves_every_kind_of_call() {
    let (lab, mut journal, request) = asked("1");
    let draft = lab.elsewhere();
    let other = Lab::reviewed();
    assert!(lab.read().check_turn(Role::Ask).is_err());
    assert!(lab.read().check_turn(Role::Methodology).is_err());
    assert!(super::super::super::slot_free(&lab.db()).is_err());
    assert!(!idle(&lab.db()).unwrap());
    assert!(!planning::held(&lab.db()).unwrap());
    assert_ne!(draft.id, lab.draft);
    begin(&mut journal, 0);
    settle(
        &mut journal,
        &request,
        0,
        reply(hypothesis("From the top.")),
    );
    assert!(super::super::super::slot_free(&lab.db()).is_ok());
    assert!(lab.read().check_turn(Role::Ask).is_ok());

    // A question about the same plan holds the slot against a round.
    configure(&other, OPERATOR);
    let job = preview(&other, "1").unwrap().grant().unwrap();
    let answer = json!({"kind":"unknown","reason":"No observations."});
    other.send(Role::Ask, "Why?", answer);
    assert!(admit(&other, &job).is_err());
}

#[test]
fn cancellation_stops_the_queue_and_keeps_earlier_answers() {
    let (lab, mut journal, request) = asked("all");
    let _owner = HomeLock::held(&lab.home);
    begin(&mut journal, 0);
    begin(&mut journal, 1);
    settle(
        &mut journal,
        &request,
        0,
        reply(hypothesis("From the top.")),
    );
    journal.update(Record::cancel).unwrap();
    assert!(journal.update(Record::cancel).is_err());
    assert_eq!(journal.record.next(), None);
    assert!(journal.record.held());
    assert!(lab.read().perspectives(1).contains("second · stopping"));

    // A valid reply that settles after cancellation is kept, not counted.
    settle(
        &mut journal,
        &request,
        1,
        reply(hypothesis("From the end.")),
    );
    assert!(!journal.record.held());
    let shown = lab.read().perspectives(1);
    assert!(shown.contains("From the top."));
    assert!(!shown.contains("From the end."));
    assert!(shown.contains("second · replied after the round stopped. Not counted"));
    assert!(shown.contains("third · not started"));
    assert!(shown.contains("1 of 3 replies · incomplete coverage · cancelled"));
    assert!(journal.update(Record::cancel).is_err());
}

#[test]
fn a_reply_past_the_shared_deadline_expires_the_round() {
    let (lab, mut journal, request) = asked("all");
    begin(&mut journal, 0);
    begin(&mut journal, 1);
    settle(
        &mut journal,
        &request,
        1,
        reply(hypothesis("From the end.")),
    );
    let deadline = journal.record.deadline_ms;
    let late = reply(hypothesis("From the top."));
    journal
        .update(|r| r.complete(0, &request, late, 5, deadline, false))
        .unwrap();
    assert_eq!(journal.record.stop, Some(Stop::Expired));
    assert_eq!(journal.record.next(), None);
    let shown = lab.read().perspectives(1);
    assert!(shown.contains("From the end."));
    assert!(!shown.contains("From the top."));
    assert!(shown.contains("deadline expired"));
}

#[test]
fn damage_blocks_new_rounds_but_never_the_plan() {
    let (lab, mut journal, request) = asked("1");
    begin(&mut journal, 0);
    settle(
        &mut journal,
        &request,
        0,
        reply(hypothesis("From the top.")),
    );
    let approval = lab.decide(Choice::Approve);

    for damage in [
        "UPDATE rounds SET number=2",
        "UPDATE rounds SET number=1, sha256='0'",
        "UPDATE rounds SET body=x'7b7d'",
    ] {
        lab.db().execute(damage, []).unwrap();
        let review = lab.read();
        assert!(review.open_plan().contains("damaged perspectives record"));
        assert!(review.perspectives(1).contains("damaged perspectives"));
        assert!(review.check_round().is_err());
        assert!(review.check_turn(Role::Ask).is_ok());
        assert_eq!(review.handoff().unwrap().decision.id, approval);
    }

    // An unreadable open round still blocks the slot, under its draft.
    lab.db().execute("UPDATE rounds SET held=1", []).unwrap();
    assert!(super::super::super::slot_free(&lab.db()).is_err());
    assert!(matches!(
        planning::reconcile(&HomeLock::held(&lab.home)),
        Some(Hold::Unreadable { draft: Some(draft), .. }) if draft == lab.draft
    ));
}

#[test]
fn a_record_cannot_claim_more_than_its_grant_or_input() {
    type Change = fn(&mut Value);
    let (lab, mut journal, request) = asked("1 2");
    begin(&mut journal, 0);
    settle(
        &mut journal,
        &request,
        0,
        reply(hypothesis("From the top.")),
    );
    let good = json!(journal.record);

    let changes: [Change; 7] = [
        |r| r["inputs"]["question"] = json!("Another?"),
        |r| r["inputs"]["terms"]["assignments"][0]["cost"] = json!("high"),
        |r| r["attempts"][0]["late"] = json!(true),
        |r| r["attempts"][0]["sent_ms"] = json!(null),
        |r| r["attempts"][0]["completion"]["observation"]["observed_model"] = json!("model-b"),
        |r| r["deadline_ms"] = json!(1),
        |r| r["stop"] = json!("uncertain"),
    ];

    for change in changes {
        let mut value = good.clone();
        change(&mut value);
        let record: Record = serde_json::from_value(value.clone()).unwrap();
        assert!(record.check().is_err(), "{value}");
    }

    // A swapped reply passes its own checks and fails against the plan.
    let mut value = good.clone();
    value["attempts"][0]["completion"]["validation"] = json!("unknown");
    let record: Record = serde_json::from_value(value).unwrap();
    assert!(record.check().is_ok());
    assert!(record.belongs(&lab.read()).is_err());
}

#[test]
fn a_busy_earlier_home_upgrades_only_once_idle() {
    let lab = pooled();
    let db = lab.db();
    db.execute_batch("DROP TABLE rounds; PRAGMA user_version=5;")
        .unwrap();
    assert!(!journal::held(&db).unwrap());
    assert!(lab.read().rounds.list.is_empty());
    assert_eq!(journal::next(&db, &lab.proposal).unwrap(), 1);
    let job = preview(&lab, "1").unwrap().grant().unwrap();
    admit(&lab, &job).unwrap();
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 8);
}
