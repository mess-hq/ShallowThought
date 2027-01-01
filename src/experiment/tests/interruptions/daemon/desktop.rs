//! Same binary, settings, client transport and durable owner as production.
//! The lost reply must leave a bookmark for exactly the admitted request.

use std::sync::atomic::AtomicBool;

use super::{finish, planning};
use crate::experiment::{
    Error,
    desktop::{Desktop, Phase},
};

#[test]
fn a_lost_receipt_and_owner_death_do_not_offer_a_second_grant() {
    let f = planning::setup();
    let mut owner = f.configured("planning-intent", &[("THO_TEST_LOSE_REPLY", "1")]);

    let client = |step| {
        finish(
            f.client("")
                .env("THO_TEST_MODE", "desktop")
                .env("THO_TEST_STEP", step),
            "",
        );
    };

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
        _ => panic!("unexpected desktop test step"),
    }

    let id = desktop.reading().unwrap().id;
    assert!(desktop.preview().is_err());
    assert!(desktop.edit("Unrelated new question").is_err());
    assert_eq!(Desktop::open().unwrap().reading().unwrap().id, id);
}
