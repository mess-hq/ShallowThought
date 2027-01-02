//! Same binary, settings, client transport and durable owner as production.
//! The lost reply must leave a bookmark for exactly the admitted request.

use std::sync::atomic::AtomicBool;

use super::{Fixture, finish, planning};
use crate::experiment::{
    Error,
    desktop::{Desktop, FollowUp, Phase, ReviewSendError, Selection},
};

#[test]
fn a_lost_receipt_and_owner_death_do_not_offer_a_second_grant() {
    let f = planning::setup();
    let mut owner = f.configured("planning-intent", &[("THO_TEST_LOSE_REPLY", "1")]);

    let client = |step| visit(&f, step);

    client("start");
    owner.checkpoint("planning-intent");
    client("open");
    owner.crash();
    client("lost");
    let mut successor = f.serve("");
    client("lost");
    successor.stop(&f);
    f.calls(&[]);
}

#[test]
fn a_lost_retry_reply_tracks_the_exact_intent_across_owner_death() {
    lost_reply("retry", "methodology-intent", "reviewing");
}

#[test]
fn a_lost_correction_reply_tracks_the_exact_intent_across_owner_death() {
    lost_reply("change", "change-intent", "changing");
}

fn lost_reply(action: &str, checkpoint: &str, phase: &str) {
    let f = planning::methodology::candidate();
    let lose = &[("THO_TEST_LOSE_REPLY", "1")];
    let mut first = f.configured("methodology-candidate", lose);
    visit(&f, "start");
    first.checkpoint("methodology-candidate");
    first.crash();
    visit(&f, "missing");

    let mut second = f.configured(checkpoint, lose);
    visit(&f, action);
    second.checkpoint(checkpoint);
    visit(&f, phase);
    second.crash();
    visit(&f, "unsettled");

    let mut successor = f.serve("");
    visit(&f, "unsettled");
    successor.stop(&f);
    visit(&f, "unsettled");
    f.calls(&["called"]);
}

fn visit(f: &Fixture, step: &str) {
    finish(
        f.client("")
            .env("THO_TEST_MODE", "desktop")
            .env("THO_TEST_STEP", step),
        "",
    );
}

pub(in crate::experiment::tests::interruptions) fn client() {
    let mut desktop = Desktop::open().unwrap();
    let cancel = AtomicBool::new(false);

    match std::env::var("THO_TEST_STEP").unwrap().as_str() {
        "start" => {
            desktop.edit("Why?").unwrap();
            let offer = desktop.preview().unwrap().unwrap();
            assert_eq!(offer.calls, 2);
            assert!(matches!(
                desktop.start(&offer.id, &cancel),
                Err(Error::PlanningReceiptUnconfirmed(_))
            ));
            assert_eq!(desktop.reading().unwrap().id, offer.id);
            assert!(desktop.start(&offer.id, &cancel).is_err());
        }
        "open" => assert_eq!(desktop.reading().unwrap().phase, Phase::Planning),
        "lost" => assert_eq!(desktop.reading().unwrap().phase, Phase::Uncertain),
        "missing" => {
            let page = desktop.reading().unwrap();
            assert_eq!(page.phase, Phase::ReviewMissing);
            let actions = page.plan.unwrap().actions;
            assert!(actions.retry.is_some() && actions.decision.is_none());
        }
        step @ ("retry" | "change") => lost_follow_up(&mut desktop, &cancel, step),
        step @ ("reviewing" | "changing" | "unsettled") => {
            let page = desktop.reading().unwrap();
            let intent = page.follow_up.unwrap();
            let plan = page.plan.unwrap();
            assert!(plan.calls.iter().any(|call| call.body.contains(&intent)));
            assert!(plan.actions.retry.is_none());
            assert!(plan.actions.change.is_none());
            assert!(plan.actions.decision.is_none());
            if step == "reviewing" {
                assert_eq!(page.phase, Phase::Reviewing);
            } else if step == "changing" {
                assert_eq!(page.phase, Phase::Changing);
            } else {
                assert_eq!(page.phase, Phase::Uncertain);
                assert!(page.detail.contains(&intent));
            }
        }
        _ => panic!("unexpected desktop test step"),
    }

    let id = desktop.reading().unwrap().id;
    assert!(desktop.preview().is_err());
    assert!(desktop.edit("Unrelated new question").is_err());
    assert_eq!(Desktop::open().unwrap().reading().unwrap().id, id);
}

fn lost_follow_up(desktop: &mut Desktop, cancel: &AtomicBool, step: &str) {
    let actions = desktop.reading().unwrap().plan.unwrap().actions;

    let (target, request, phase) = if step == "change" {
        (
            actions.change.unwrap(),
            FollowUp::Change("Report medians.".into()),
            Phase::Changing,
        )
    } else {
        (actions.retry.unwrap(), FollowUp::Retry, Phase::Reviewing)
    };

    // A definitive cancellation before the frame leaves the client can
    // release its reservation. The next preview must spend a fresh ID.
    let cancelled = desktop.preview_review(&target, request.clone()).unwrap();
    assert!(matches!(
        desktop.send_review(&cancelled.id, &AtomicBool::new(true)),
        Err(ReviewSendError::NotSent(_))
    ));
    assert!(desktop.reading().unwrap().follow_up.is_none());

    let offer = desktop.preview_review(&target, request.clone()).unwrap();
    assert_ne!(offer.id, cancelled.id);
    assert_eq!(offer.planner.is_some(), step == "change");
    assert_eq!(offer.calls, if step == "change" { 2 } else { 1 });
    assert!(matches!(
        desktop.send_review(&offer.id, cancel),
        Err(ReviewSendError::Unconfirmed(
            Error::PlanningReceiptUnconfirmed(_)
        ))
    ));
    assert!(desktop.send_review(&offer.id, cancel).is_err());
    assert!(desktop.preview_review(&target, request).is_err());

    // Force a failed snapshot without disrupting the live owner's database.
    // The local ID is a hint only. No verified plan or actions are available.
    let unreadable = desktop.revision(Selection::Earlier(0)).unwrap();
    assert_eq!(unreadable.phase, Phase::Unconfirmed);
    assert!(unreadable.detail.contains(&offer.id));
    assert!(unreadable.plan.is_none() && unreadable.follow_up.is_none());

    let reopened = Desktop::open().unwrap();
    for reader in [&*desktop, &reopened] {
        let page = reader.reading().unwrap();
        assert_eq!(page.follow_up.as_deref(), Some(offer.id.as_str()));
        assert_eq!(page.phase, phase);
        let actions = page.plan.unwrap().actions;
        assert!(actions.change.is_none() && actions.retry.is_none() && actions.decision.is_none());
    }
}
