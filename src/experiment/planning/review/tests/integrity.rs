//! Damage and unsupported versions are different failures. Recompute the
//! outer checksum so the inner checks, too, have to catch the change.

use super::*;
use crate::experiment::planning::{
    head::Head,
    review::contract::{Validation, validate},
};

fn alter(lab: &Lab, index: i64, from: &str, to: &str) {
    let db = lab.db();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT body FROM review_events WHERE number=?",
            [index],
            |r| r.get(0),
        )
        .unwrap();
    let changed = String::from_utf8(bytes.clone())
        .unwrap()
        .replacen(from, to, 1)
        .into_bytes();
    assert_ne!(changed, bytes, "{from}");
    let sha256 = digest(&changed);
    db.execute(
        "UPDATE review_events SET body=?,sha256=? WHERE number=?",
        (&changed, &sha256, index),
    )
    .unwrap();
    db.execute(
        "UPDATE review_heads SET sha256=? WHERE number=?",
        (&sha256, index),
    )
    .unwrap();
}

#[test]
fn wrong_parent_source_quote_grant_or_decision_never_supplies_a_handoff() {
    for case in [
        "parent",
        "source",
        "quote",
        "action",
        "approval",
        "requirement",
        "future",
        "missing",
    ] {
        let lab = Lab::new();
        let v1 = lab.read();
        let v2 = lab.send(Role::Change, CORRECTION, replacement(&v1));
        lab.assess();
        let id = lab.decide(Choice::Approve);
        assert_eq!(lab.read().handoff().unwrap().decision.id, id);
        let other = "a".repeat(64);

        match case {
            "parent" => alter(&lab, 2, &v1.original.sha256, &other),
            "source" => alter(&lab, 1, &v1.source.record_sha256, &other),
            "quote" => alter(
                &lab,
                2,
                r#"\"quote\":\"second\""#,
                r#"\"quote\":\"absent\""#,
            ),
            "action" => alter(&lab, 1, Role::Change.grant(), Role::Ask.grant()),
            "approval" => alter(
                &lab,
                5,
                &format!(
                    r#""revision":2,"plan_sha256":"{}","action""#,
                    v2.latest().sha256
                ),
                &format!(r#""revision":2,"plan_sha256":"{other}","action""#),
            ),
            "requirement" => alter(
                &lab,
                5,
                r#""evaluator_review_required":false"#,
                r#""evaluator_review_required":true"#,
            ),
            "future" => alter(&lab, 5, r#""version":2"#, r#""version":22,"extra":0"#),
            _ => {
                lab.decide(Choice::Withdraw);
                lab.db()
                    .execute("DELETE FROM review_events WHERE number=6", [])
                    .unwrap();
            }
        }

        let saved = lab.read();

        let expected = if case == "future" {
            "unsupported review"
        } else {
            "damaged review"
        };

        assert!(
            saved.summary().contains(expected),
            "{case}: {}",
            saved.summary()
        );
        assert!(matches!(
            saved.handoff(),
            Err(decision::Unavailable::Unverified(_))
        ));
        assert!(saved.confirm(Choice::Approve, true).is_err());
        assert!(saved.check_turn(Role::Ask).is_err());
        assert!(saved.show_plan(Some(1)).contains("Compare orders."));
        assert_eq!(saved.original.sha256, v1.original.sha256);

        if case == "future" {
            assert!(saved.show_plan(Some(2)).contains(CORRECTION));
        }
    }
}

#[test]
fn message_and_role_validation_are_separate_from_semantic_judgment() {
    let lab = Lab::new();
    let review = lab.read();

    let check = |role, answer: &Value| {
        validate(
            &review,
            role,
            &json!({"version":1,"answer":answer}).to_string(),
        )
        .0
    };

    let original = answer();
    assert_eq!(check(Role::Ask, &original), Validation::Answer);
    assert_eq!(check(Role::Change, &original), Validation::InvalidReply);

    for (path, invalid) in [
        ("/citations/0/first", json!(0)),
        ("/citations/0/last", json!(1)),
        ("/citations/0/source_id", json!("s001")),
        ("/citations/0/quote", json!("first")),
        ("/citations", json!([])),
        ("/citations/0", json!(["claim", "s002", 2, 2, "second"])),
        ("/explanation", json!("hidden\u{202e}")),
        ("/explanation", json!("x".repeat(4097))),
    ] {
        let mut value = original.clone();
        *value.pointer_mut(path).unwrap() = invalid;
        assert_eq!(check(Role::Ask, &value), Validation::InvalidReply, "{path}");
    }

    for invalid in [
        r#"{"version":1,"answer":{"kind":"unknown","reason":"x","reason":"y"}}"#,
        r#"{"version":1,"answer":{"kind":"unknown","reason":"x","approve":true}}"#,
        r#"{"version":2,"answer":{"kind":"unknown","reason":"x"}}"#,
        r#"[1,{"kind":"unknown","reason":"x"}]"#,
    ] {
        assert_eq!(
            validate(&review, Role::Ask, invalid).0,
            Validation::InvalidReply
        );
    }

    assert_eq!(
        validate(&review, Role::Ask, &"x".repeat(32769)).0,
        Validation::Oversized
    );
    let mut plan = replacement(&review);
    plan["plan"]["comparisons"][0]["predictions"] = json!(["incomplete"]);
    assert_eq!(check(Role::Change, &plan), Validation::InvalidReply);
    assert_eq!(
        check(Role::Ask, &replacement(&review)),
        Validation::InvalidReply
    );
}

#[test]
fn preview_binds_every_input_and_rejects_reused_planning_authority() {
    let lab = Lab::new();
    let grant = lab
        .preview(Role::Change, CORRECTION)
        .unwrap()
        .grant()
        .unwrap();
    let raw = json!(grant);

    for (path, value) in [
        ("/grant/name", json!("codex-planning-v1")),
        ("/grant/inputs_sha256", json!("1".repeat(64))),
        ("/inputs/settings/seconds", json!(11)),
        ("/inputs/settings/profile", json!("alias")),
        ("/inputs/settings/reviewer/profile", json!("alias")),
        (
            "/inputs/settings/reviewer/launch_sha256",
            json!("4".repeat(64)),
        ),
        ("/launch/reviewer/operator/codex/model", json!("another")),
        ("/launch/primary/operator/codex/model", json!("another")),
        ("/launch/reviewer/login/home", json!("/fixture")),
        ("/launch/reviewer", json!(null)),
        ("/inputs/settings/environment_sha256", json!("2".repeat(64))),
        ("/inputs/settings/launch_sha256", json!("3".repeat(64))),
        ("/inputs/message", json!("Instead remove the checks.")),
        ("/inputs/role", json!("ask")),
        ("/inputs/stdin_sha256", json!("4".repeat(64))),
        ("/inputs/schema_sha256", json!("5".repeat(64))),
        ("/stamp/revision", json!(2)),
        ("/stamp/source/review_required", json!(true)),
        ("/stamp/plan_sha256", json!("6".repeat(64))),
        ("/path", json!([46])),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(
            lab.granted(serde_json::from_value(changed).unwrap())
                .is_err(),
            "{path}"
        );
        assert!(lab.read().tip.is_none());
    }

    let job = lab.granted(grant).unwrap();
    finish(&job, replacement(&lab.read())).unwrap();
    assert!(lab.granted(serde_json::from_value(raw).unwrap()).is_err());
    assert_eq!(lab.read().turns.len(), 1);
    assert_eq!(lab.read().number(), 2);
}

#[test]
fn an_admission_limit_cannot_silently_discard_a_constraint() {
    let lab = Lab::new();
    let mut review = lab.read();
    review.original.corrections = vec!["x".repeat(4096); 50];
    let source = lab.preview(Role::Ask, "Why?").unwrap();
    assert!(source.inspect().unwrap().contains("second"));
    let bytes = serde_json::to_vec(&contract::Request::new(&review, Role::Ask, "Why?")).unwrap();
    assert!(bytes.len() > 192 * 1024);
    assert!(matches!(
        calls::bounded(&review, Role::Ask, "Why?"),
        Err(Error::ReviewInputTooLarge)
    ));

    for note in ["", "bad\u{1b}", &"µ".repeat(2049)] {
        assert!(matches!(
            calls::bounded(&lab.read(), Role::Change, note),
            Err(Error::InvalidReviewMessage)
        ));
    }

    assert!(calls::bounded(&lab.read(), Role::Ask, "bad\u{1b}").is_err());
    let mut retained = lab.read();
    retained.selected[0].source.path = ".git/auth.json".into();
    assert!(retained.sources().contains(".git/auth.json"));
    assert!(calls::bounded(&retained, Role::Ask, "Why?").is_err());
}

#[test]
fn a_new_proposal_cannot_adopt_or_reactivate_the_previous_approval() {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    let mut next: Record = serde_json::from_str(ORIGINAL).unwrap();
    next.inputs.id = format!("proposal-{}", "b".repeat(32));
    next.inputs.number += 1;
    next.grant.inputs_sha256 = hash(&next.inputs).unwrap();

    for (i, attempt) in next.attempts.iter_mut().enumerate() {
        attempt.id = format!("{}-call-{}", next.inputs.id, i + 1);
    }

    fixture::insert(&lab.db(), &serde_json::to_vec(&next).unwrap());
    Head::advance(&lab.db(), &lab.draft, &next.inputs.id, 2).unwrap();
    let old = lab.read();
    assert!(matches!(
        old.handoff(),
        Err(decision::Unavailable::Historical)
    ));
    assert!(old.confirm(Choice::Approve, true).is_err());
    assert!(old.history().contains("Decision history"));
    let current = Review::load(&lab.home, &next.inputs.id).unwrap();
    assert!(matches!(
        current.handoff(),
        Err(decision::Unavailable::Unapproved)
    ));
    assert_ne!(current.latest().sha256, old.latest().sha256);
    assert!(current.confirm(Choice::Approve, false).is_err());
    seed(&lab.home, &next.inputs.id);
    Review::load(&lab.home, &next.inputs.id)
        .unwrap()
        .confirm(Choice::Approve, false)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
    assert!(lab.read().handoff().is_err());
}

#[test]
fn a_conditional_review_cannot_change_its_parent_budget_or_disclosure() {
    for case in [
        "parent", "grant", "deadline", "owner", "profile", "launch", "stdin", "version",
    ] {
        let lab = Lab::new();
        let before = lab.read();
        let author = lab
            .admit(lab.preview(Role::Change, CORRECTION).unwrap())
            .unwrap();
        let next = author
            .finish(
                response(replacement(&before)),
                1,
                crate::experiment::store::now_ms().unwrap(),
                false,
            )
            .unwrap()
            .unwrap();
        let candidate = lab.read();
        assert!(candidate.confirm(Choice::Approve, true).is_err());
        let launch = lab.launch();
        let dispatch = || next.admit(&launch, lab.home.as_os_str(), false, false);
        let reviewer = dispatch().unwrap().unwrap();
        assert_eq!(reviewer.deadline_ms, author.deadline_ms);
        assert!(dispatch().is_err());
        let pending = lab.read();
        let intent = &pending.pending().unwrap().intent;
        assert_eq!(intent.parent.as_ref(), Some(&author.id));
        assert_eq!(intent.grant, pending.turns[0].intent.grant);

        match case {
            "parent" => alter(&lab, 3, &author.id, &reviewer.id),
            "grant" => alter(&lab, 3, Role::Change.grant(), Role::Methodology.grant()),
            "deadline" => alter(
                &lab,
                3,
                &format!(r#""deadline_ms":{}"#, author.deadline_ms),
                &format!(r#""deadline_ms":{}"#, author.deadline_ms + 1),
            ),
            "owner" => alter(&lab, 3, "test-owner", "different-owner"),
            "profile" => alter(&lab, 3, r#""profile":"codex""#, r#""profile":"alias""#),
            "launch" => alter(
                &lab,
                3,
                &intent.inputs.settings.launch_sha256,
                &"9".repeat(64),
            ),
            "stdin" => alter(&lab, 3, "Independently challenge", "Silently accept"),
            _ => alter(&lab, 3, r#""version":2"#, r#""version":1"#),
        }

        let damaged = lab.read();
        assert!(damaged.summary().contains("damaged review"), "{case}");
        assert_eq!(damaged.latest().sha256, candidate.latest().sha256);
        assert!(damaged.confirm(Choice::Approve, false).is_err());
        assert!(finish(&reviewer, methodology::supported(&candidate)).is_err());
    }
}
