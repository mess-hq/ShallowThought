//! A pool can change while a person reads it. Their answer belongs to the
//! rows they saw, and only those rows may reach a grant.

use super::*;
use crate::experiment::definition::agents::{DraftSettings, Scope};

fn moved(roster: &Roster, lab: &Lab) -> Option<String> {
    roster.moved(&lab.home).unwrap()
}

#[test]
fn a_grant_binds_the_rows_on_screen_and_never_a_later_meaning() {
    let lab = pooled();
    let seen = roster(&lab);
    assert_eq!(moved(&seen, &lab), None);
    configure(&lab, &OPERATOR.replace("model-a", "model-d"));
    assert!(moved(&seen, &lab).is_some());

    // The edit lands after the last check and before the code appears.
    let launches = vec![launch(&lab, "first")];
    let names = ["first".to_owned()];
    let shown = Preview::freeze(&lab.read(), &lab.home, QUESTION, seen, &names, launches).unwrap();
    assert_eq!(shown.inputs.terms.assignments[0].model(), "model-a");
    assert!(
        shown
            .summary()
            .contains("[x] first   Codex · model-a · cost low")
    );
    assert!(
        shown
            .inspect()
            .unwrap()
            .contains("first · Codex · model-a\n")
    );
    assert!(admit(&lab, &shown.grant().unwrap()).is_err());
    assert!(idle(&lab.db()).unwrap());
    assert!(lab.read().rounds.list.is_empty());
}

#[test]
fn each_visible_change_is_named_before_a_new_choice() {
    let listed = r#"["first", "second", "third"]"#;

    for (old, new, expected) in [
        (
            "model-a",
            "model-d",
            "  first · Codex · model-a · cost low → Codex · model-d · cost low",
        ),
        (
            "cost = \"low\"\n",
            "",
            "  first · Codex · model-a · cost low → Codex · model-a · cost unknown",
        ),
        (listed, r#"["second", "third"]"#, "  first · removed"),
        (
            listed,
            r#"["third", "first", "second"]"#,
            "  order · first, second, third → third, first, second",
        ),
        ("max_parallel = 2", "max_parallel = 1", "at once → 1"),
        (
            "[pools.research]",
            "[pools.other]",
            "  pool · research → other",
        ),
        (
            "version = 1",
            "version = 1 # A private remark.",
            "The listed agents look the same",
        ),
    ] {
        let lab = pooled();
        let seen = roster(&lab);
        configure(&lab, &OPERATOR.replace(old, new));
        let shown = moved(&seen, &lab).unwrap();
        assert!(shown.starts_with("The pool changed while you were choosing."));
        assert!(shown.contains(expected), "{expected}\n{shown}");
        assert!(!shown.contains("Private note") && !shown.contains("remark"));
    }

    let lab = pooled();
    let seen = roster(&lab);
    let (pools, _) = OPERATOR.split_once("[pools.research]").unwrap();
    configure(&lab, pools);
    let shown = moved(&seen, &lab).unwrap();
    assert!(shown.contains("No research pool is chosen now."));
}

#[test]
fn an_undone_draft_edit_still_retires_an_answer() {
    let lab = pooled();
    let seen = roster(&lab);
    let mut db = lab.db();

    for pool in [true, false] {
        let mut settings = DraftSettings::load(&lab.home, &db, &lab.draft).unwrap();

        if pool {
            settings.preferences.choose_pool("research").unwrap();
        } else {
            settings.preferences.restore();
        }

        settings.save(&mut db, Scope::Investigation).unwrap();
    }

    let shown = moved(&seen, &lab).unwrap();
    assert!(shown.contains("this draft's agent choices changed"));
}
