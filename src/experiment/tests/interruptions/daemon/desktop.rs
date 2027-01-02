//! Same binary, settings, client transport and durable owner as production.
//! The lost reply must leave a bookmark for exactly the admitted request.

use std::sync::atomic::AtomicBool;

use super::{Fixture, finish, planning};
use crate::experiment::{
    Error,
    desktop::{Desktop, FollowUp, Phase},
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
    let f = planning::methodology::candidate();
    let lose = &[("THO_TEST_LOSE_REPLY", "1")];
    let mut first = f.configured("methodology-candidate", lose);
    visit(&f, "start");
    first.checkpoint("methodology-candidate");
    first.crash();
    visit(&f, "missing");

    let mut second = f.configured("methodology-intent", lose);
    visit(&f, "retry");
    second.checkpoint("methodology-intent");
    visit(&f, "reviewing");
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
        "retry" => lost_retry(&mut desktop, &cancel),
        step @ ("reviewing" | "unsettled") => {
            let page = desktop.reading().unwrap();
            let intent = page.follow_up.unwrap();
            let plan = page.plan.unwrap();
            assert!(plan.calls.iter().any(|call| call.body.contains(&intent)));
            assert!(plan.actions.retry.is_none());
            assert!(plan.actions.change.is_none());
            assert!(plan.actions.decision.is_none());
            if step == "reviewing" {
                assert_eq!(page.phase, Phase::Reviewing);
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

fn lost_retry(desktop: &mut Desktop, cancel: &AtomicBool) {
    let actions = desktop.reading().unwrap().plan.unwrap().actions;
    let target = actions.retry.unwrap();
    let offer = desktop.preview_review(&target, FollowUp::Retry).unwrap();
    assert!(offer.planner.is_none() && offer.calls == 1);
    assert!(matches!(
        desktop.send_review(&offer.id, cancel),
        Err(Error::PlanningReceiptUnconfirmed(_))
    ));
    assert!(desktop.send_review(&offer.id, cancel).is_err());
    assert!(desktop.preview_review(&target, FollowUp::Retry).is_err());

    let page = Desktop::open().unwrap().reading().unwrap();
    assert_eq!(page.follow_up.as_deref(), Some(offer.id.as_str()));
    assert_eq!(page.phase, Phase::Reviewing);
}
