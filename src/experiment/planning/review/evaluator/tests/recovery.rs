//! Lost owners, a shared slot, damaged rows and an upgrade.

use std::{thread, time::Duration};

use super::*;
use crate::experiment::{
    planning::{self, Hold},
    service::HomeLock,
};

fn started() -> (Lab, Journal, Request) {
    let lab = approved();
    let (mut journal, request) = admit(&lab, &granted(&lab)).unwrap();
    begin(&mut journal);
    (lab, journal, request)
}

#[test]
fn a_lost_owner_owes_an_account_and_its_late_reply_changes_nothing() {
    let (lab, mut journal, request) = started();
    let id = journal.record.inputs.id.clone();
    planning::questions::check_provider_successor(&lab.home, &lab.proposal, &id);
    let owner = HomeLock::held(&lab.home);
    let hold = planning::reconcile(&owner);
    assert_eq!(
        hold,
        Some(Hold::Unsettled {
            draft: lab.draft.clone(),
            proposal: id.clone()
        })
    );
    assert!(
        hold.as_ref()
            .unwrap()
            .to_string()
            .contains("unsettled evaluator call")
    );
    let review = lab.read();
    assert_eq!(review.unsettled(), Some(id.as_str()));
    let view = review.evaluator(None, Part::Summary);
    assert!(view.contains("Its result and cost are unknown"), "{view}");
    assert!(view.contains("account for the lost call"), "{view}");
    assert!(review.check_prepare().is_err());

    let timing = Timing {
        elapsed_ms: 5,
        now: journal.record.accepted_ms + 5,
        expired: false,
    };
    let late = journal.update(|r, _, loss| r.complete(&request, reply(&draft()), timing, loss));
    assert!(late.is_err());
    assert_eq!(planning::reconcile(&owner), hold);
    assert!(planning::settle(&owner, "prepare-other").is_err());
    planning::settle(&owner, &id).unwrap();
    assert!(planning::settle(&owner, &id).is_err());
    assert_eq!(planning::reconcile(&owner), None);

    // Accounting grants nothing. Only a new preview can ask again.
    let review = lab.read();
    assert!(!review.has_draft());
    assert!(review.history().contains("accounted for"));
    assert!(review.history().contains("Potentially billed 1"));
    run(&lab, reply(&draft()));
    assert!(lab.read().prepared());
}

#[test]
fn a_missing_proposal_leaves_only_accounting_for_the_single_author() {
    let (lab, journal, _) = started();
    let owner = HomeLock::held(&lab.home);
    let db = lab.db();
    let id = journal.record.inputs.id;
    db.execute("DELETE FROM proposals WHERE id=?", [&lab.proposal])
        .unwrap();
    let calls = || Review::calls_without_plan(&db, &lab.home, &lab.draft, None).join("\n");
    let before = lab.saved();
    let pending = calls();
    assert!(pending.contains(&format!("Pending evaluator request {id}")));
    assert!(!pending.contains("Unsettled"));
    assert!(Review::calls_without_plan(&db, &lab.home, "other", None).is_empty());
    drop(owner);
    let lost = calls();
    assert!(lost.contains(&format!("Unsettled evaluator request {id}")));
    assert!(lost.contains("Potentially billed 1"));
    assert!(lost.contains("Author ") && lost.contains("usage unknown"));
    assert_eq!(lab.saved(), before);

    let owner = HomeLock::held(&lab.home);
    assert!(matches!(
        planning::reconcile(&owner),
        Some(Hold::Unsettled { .. })
    ));
    planning::settle(&owner, &id).unwrap();
    let saved = calls();
    assert!(saved.contains(&format!("Accounted evaluator request {id}")));
    assert!(saved.contains("result and cost stay unknown"));
    assert!(!saved.contains("Unsettled"));
}

#[test]
fn an_owner_lost_before_any_intent_owes_nothing() {
    let lab = approved();
    admit(&lab, &granted(&lab)).unwrap();
    assert!(!idle(&lab.db()).unwrap());
    assert_eq!(planning::reconcile(&HomeLock::held(&lab.home)), None);
    assert!(idle(&lab.db()).unwrap());
    let history = lab.read().history();
    assert!(history.contains("stopped before an agent started"));
    assert!(history.contains("Potentially billed 0"));
}

// The owner reconciles once after a failed job. Any writer active at that
// moment used to leave the slot blocked until the daemon restarted.
#[test]
fn reconciling_waits_for_another_writer_and_frees_the_slot() {
    let lab = approved();
    admit(&lab, &granted(&lab)).unwrap();
    let owner = HomeLock::held(&lab.home);
    let writer = lab.db();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let hold = thread::scope(|scope| {
        scope.spawn(move || {
            thread::sleep(Duration::from_millis(200));
            writer.execute_batch("COMMIT").unwrap();
        });
        planning::reconcile(&owner)
    });
    assert_eq!(hold, None);
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert_eq!(record.stop, Some(Stop::Interrupted));
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn one_slot_serves_a_preparation_and_every_other_call() {
    let lab = approved();
    let _owner = HomeLock::held(&lab.home);
    let job = granted(&lab);
    let asked = json!(lab.read().number());
    assert_eq!(asked, json!(1));
    let (mut journal, request) = admit(&lab, &job).unwrap();
    assert!(super::super::super::slot_free(&lab.db()).is_err());
    assert!(lab.read().check_turn(Role::Ask).is_err());
    assert!(lab.read().check_round().is_err());
    let other = lab.elsewhere();
    let planned = lab.request(&other).unwrap();
    let refused = lab.propose(&planned).err().unwrap().to_string();
    assert!(refused.contains("evaluator call holds"), "{refused}");
    begin(&mut journal);
    settle(&mut journal, &request, failed());
    assert!(lab.read().check_turn(Role::Ask).is_ok());

    // A planning call for another draft holds the slot against this one.
    let job = granted(&lab);
    lab.propose(&planned).unwrap();
    assert!(admit(&lab, &job).is_err());
}

#[test]
fn cancellation_keeps_the_reply_and_leaves_the_approval_alone() {
    let (lab, mut journal, request) = started();
    let approval = lab.read().handoff().unwrap().decision.id.clone();
    journal.update(|r, _, _| r.cancel()).unwrap();
    assert!(journal.update(|r, _, _| r.cancel()).is_err());
    settle(&mut journal, &request, reply(&draft()));
    let review = lab.read();
    assert_eq!(review.handoff().unwrap().decision.id, approval);
    assert!(!review.prepared());
    let view = review.evaluator(None, Part::Summary);
    assert!(
        view.contains("it arrived after its call was stopped"),
        "{view}"
    );
    assert!(review.check_prepare().is_ok());
}

#[test]
fn a_reply_at_the_deadline_expires_the_call() {
    let (lab, mut journal, request) = started();
    let timing = Timing {
        elapsed_ms: 5,
        now: journal.record.deadline_ms,
        expired: false,
    };
    journal
        .update(|r, _, loss| r.complete(&request, reply(&draft()), timing, loss))
        .unwrap();
    assert_eq!(journal.record.stop, Some(Stop::Expired));
    assert!(!lab.read().prepared());
}

#[test]
fn damage_is_reported_and_never_promotes_an_older_draft() {
    let lab = approved();
    run(&lab, reply(&draft()));
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    run(&lab, reply(&draft()));
    let approval = lab.read().handoff().unwrap().decision.id.clone();

    for damage in [
        "DELETE FROM preparations WHERE number=2",
        "DELETE FROM preparations",
        "DELETE FROM preparation_heads",
        "UPDATE preparation_heads SET number=1",
        "UPDATE preparations SET body=CAST(replace(CAST(body AS TEXT),'check()','pass()') AS BLOB) WHERE number=2",
        "UPDATE preparations SET sha256='0' WHERE number=2",
        "UPDATE preparations SET held=1 WHERE number=2",
        "DELETE FROM preparations WHERE number=1",
    ] {
        let mut db = lab.db();
        let copy = lab.home.with_extension("copy");
        fs::copy(lab.home.join("drafts.sqlite3"), &copy).unwrap();
        let tx = db.transaction().unwrap();
        assert!(tx.execute(damage, []).unwrap() > 0);
        tx.commit().unwrap();
        let review = lab.read();
        assert!(!review.prepared(), "{damage}");
        assert!(review.check_prepare().is_err(), "{damage}");
        let view = review.evaluator(None, Part::Summary);
        assert!(view.contains("Preserve the private"), "{damage}\n{view}");
        assert_eq!(review.handoff().unwrap().decision.id, approval);
        assert!(review.check_turn(Role::Ask).is_ok(), "{damage}");
        fs::copy(&copy, lab.home.join("drafts.sqlite3")).unwrap();
    }

    assert!(lab.read().prepared());
}

#[test]
fn a_rehashed_body_still_has_to_match_its_reply_and_approval() {
    type Change = fn(&mut Value);
    let (lab, mut journal, request) = started();
    settle(&mut journal, &request, reply(&draft()));
    let good = json!(journal.record);

    // These no longer describe one consistent call.
    let broken: [Change; 7] = [
        |r| r["basis"]["evaluator_review_required"] = json!(true),
        |r| r["inputs"]["settings"]["profile"] = json!("other"),
        |r| r["attempt"]["late"] = json!(true),
        |r| r["attempt"]["sent_ms"] = json!(null),
        |r| r["deadline_ms"] = json!(1),
        |r| r["stop"] = json!("uncertain"),
        |r| r["version"] = json!(2),
    ];

    for change in broken {
        let mut value = good.clone();
        change(&mut value);
        let record: Record = serde_json::from_value(value.clone()).unwrap();
        assert!(record.check().is_err(), "{value}");
    }

    // These pass their own checks and fail against the plan and the bytes.
    let swapped: [Change; 4] = [
        |r| {
            let text = r["attempt"]["completion"]["message"]["Ok"]
                .as_str()
                .unwrap();
            let text = text.replace("check()", "pass()");
            r["attempt"]["completion"]["message"]["Ok"] = json!(text);
        },
        |r| r["draft"]["source_sha256"] = json!("0".repeat(64)),
        |r| r["draft"] = json!(null),
        |r| r["attempt"]["completion"]["observation"]["usage"] = json!(null),
    ];

    for (index, change) in swapped.into_iter().enumerate() {
        let mut value = good.clone();
        change(&mut value);

        if index == 3 {
            // An elapsed time is part of the bound submission as well.
            value["attempt"]["completion"]["elapsed_ms"] = json!(6);
        }

        let record: Record = serde_json::from_value(value).unwrap();
        assert!(record.check().is_ok(), "case {index}");
        assert!(record.belongs(&lab.read()).is_err(), "case {index}");
    }
}

#[test]
fn a_busy_earlier_home_upgrades_only_once_idle() {
    let lab = approved();
    let job = lab.request(&lab.elsewhere()).unwrap();
    let mut held = lab.propose(&job).unwrap();
    let earlier = "DROP TABLE preparation_hold; DROP TABLE preparations;
                   DROP TABLE preparation_heads; PRAGMA user_version=6;";
    lab.db().execute_batch(earlier).unwrap();
    assert!(!super::super::held(&lab.db()).unwrap());
    assert!(!lab.read().has_preparations());
    assert!(admit(&lab, &granted(&lab)).is_err());
    lab.elsewhere();
    assert_eq!(lab.version(), 6);
    held.record.stop = Some(Stop::Cancelled);
    held.save().unwrap();
    run(&lab, reply(&draft()));
    assert_eq!(lab.version(), 8);

    // Resetting the header hides neither the draft nor an open call.
    lab.db().execute_batch("PRAGMA user_version=6;").unwrap();
    assert!(lab.read().prepared());
}

#[test]
fn an_independent_slot_detects_a_lost_attempt_or_a_lost_hold() {
    for fault in [
        "UPDATE preparations SET held=0",
        "DELETE FROM preparations",
        "DELETE FROM preparation_hold",
        "UPDATE preparation_hold SET sha256='0'",
        "DROP TABLE preparation_hold",
        "PRAGMA user_version=6; DELETE FROM preparations",
    ] {
        let (lab, mut journal, _) = started();
        let owner = HomeLock::held(&lab.home);
        lab.db().execute_batch(fault).unwrap();
        assert!(
            matches!(
                planning::reconcile(&owner),
                Some(Hold::Unreadable { draft: Some(draft), .. }) if draft == lab.draft
            ),
            "{fault}"
        );
        assert!(!idle(&lab.db()).unwrap(), "{fault}");
        assert!(journal.update(|r, _, _| r.cancel()).is_err(), "{fault}");
        assert!(
            planning::settle(&owner, &journal.record.inputs.id).is_err(),
            "{fault}"
        );
    }
}

#[test]
fn a_failed_slot_release_rolls_back_the_account() {
    let (lab, journal, _) = started();
    let owner = HomeLock::held(&lab.home);
    let id = &journal.record.inputs.id;
    let held = planning::reconcile(&owner);
    assert!(matches!(held, Some(Hold::Unsettled { .. })));
    lab.db()
        .execute_batch(
            "CREATE TRIGGER deny_release BEFORE DELETE ON preparation_hold
             BEGIN SELECT RAISE(ABORT, 'cannot release'); END;",
        )
        .unwrap();
    assert!(planning::settle(&owner, id).is_err());
    assert_eq!(planning::reconcile(&owner), held);
    assert_eq!(lab.read().unsettled(), Some(id.as_str()));
    lab.db().execute_batch("DROP TRIGGER deny_release").unwrap();
    planning::settle(&owner, id).unwrap();
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn a_broken_head_excludes_a_reply_even_if_the_reference_returns() {
    let (lab, mut journal, request) = started();
    lab.db()
        .execute("DELETE FROM preparation_heads", [])
        .unwrap();
    assert_eq!(journal.observe_loss().unwrap(), Some(Loss::Preparation));
    assert!(lab.read().check_prepare().is_err());

    // Restore the reference before settlement, without a retirement write.
    lab.db()
        .execute(
            "INSERT INTO preparation_heads SELECT proposal,id,number FROM preparations",
            [],
        )
        .unwrap();
    settle(&mut journal, &request, reply(&draft()));
    assert!(!journal.record.counted());
    assert!(idle(&lab.db()).unwrap());
    let review = lab.read();
    assert!(!review.prepared());
    assert!(
        review
            .history()
            .contains("preparation history cannot be verified")
    );
    assert!(review.check_prepare().is_ok());
}

#[test]
fn a_format_seven_attempt_settles_before_the_slot_upgrade() {
    let (lab, journal, _) = started();
    lab.db()
        .execute_batch("DROP TABLE preparation_hold; PRAGMA user_version=7;")
        .unwrap();
    lab.elsewhere();
    assert_eq!(lab.version(), 7);
    let owner = HomeLock::held(&lab.home);
    assert!(matches!(
        planning::reconcile(&owner),
        Some(Hold::Unsettled { .. })
    ));
    planning::settle(&owner, &journal.record.inputs.id).unwrap();
    assert_eq!(lab.version(), 7);
    run(&lab, reply(&draft()));
    assert_eq!(lab.version(), 8);
    assert!(lab.read().prepared());
    assert!(lab.read().history().contains("accounted for"));
}

#[test]
fn a_format_seven_upgrade_cannot_erase_evidence_of_a_lost_attempt() {
    for fault in ["UPDATE preparations SET held=0", "DELETE FROM preparations"] {
        let (lab, _, _) = started();
        lab.db()
            .execute_batch("DROP TABLE preparation_hold; PRAGMA user_version=7;")
            .unwrap();
        lab.db().execute(fault, []).unwrap();
        lab.elsewhere();
        assert_eq!(lab.version(), 7);
        assert!(matches!(
            planning::reconcile(&HomeLock::held(&lab.home)),
            Some(Hold::Unreadable { .. })
        ));
    }
}

#[test]
fn a_gap_before_the_active_row_still_exposes_the_cost_and_accounting() {
    let lab = approved();
    run(&lab, failed());
    let (mut journal, _) = admit(&lab, &granted(&lab)).unwrap();
    begin(&mut journal);
    let id = &journal.record.inputs.id;
    lab.db()
        .execute("DELETE FROM preparations WHERE number=1", [])
        .unwrap();
    let owner = HomeLock::held(&lab.home);
    assert!(matches!(
        planning::reconcile(&owner),
        Some(Hold::Unsettled { .. })
    ));
    let review = lab.read();
    assert_eq!(review.unsettled(), Some(id.as_str()));
    let history = review.evaluator(None, Part::History);
    assert!(history.contains(id) && history.contains("Potentially billed 1"));
    assert!(history.contains(&journal.record.inputs.stdin_sha256));
    assert!(history.contains("Elapsed time, observed model and usage unknown"));
    planning::settle(&owner, id).unwrap();
    assert!(idle(&lab.db()).unwrap());

    let path = lab.home.join("drafts.sqlite3");
    let saved = fs::read(&path).unwrap();
    let reopened = lab.read();
    let history = reopened.evaluator(None, Part::History);
    assert!(history.contains("damaged evaluator record"));
    assert!(history.contains(id) && history.contains("accounted for"));
    assert!(
        history.contains("Potentially billed 1")
            && history.contains("result and cost stay unknown")
    );
    assert!(reopened.unsettled().is_none());
    assert!(reopened.check_prepare().is_err());
    assert_eq!(fs::read(path).unwrap(), saved);

    lab.db()
        .execute("UPDATE preparations SET sha256='damaged'", [])
        .unwrap();
    assert!(!lab.read().evaluator(None, Part::History).contains(id));
}
