use serde_json::Value;

use super::*;
use crate::experiment::planning::contract::Request;

pub(super) fn proposal() -> Value {
    json!({
        "version": 1,
        "answer": {
            "kind": "proposal",
            "decision": "Should we reorder?",
            "constraints": "Keep both.",
            "user_statements": "Why?",
            "observations": [{"claim":"Second occurs later.", "source_id":"s002",
                "first":2, "last":2, "quote":"second"}],
            "hypotheses": ["Readers stop at one.", "Readers scan both."],
            "unknowns": "Reader behavior.",
            "first_test": "Compare orders.",
            "rationale": "Changes the first thing seen.",
            "comparisons": [{"vary":"Order", "hold_fixed":"Content", "measure":"Items seen",
                "correctness":"Same words", "predictions":["First only", "Both"]}],
            "stop": "Stop if either is missing.",
            "reuse": "Original text.",
            "evaluator_work": "Record choices.",
            "resources": "Two files.",
            "assumptions": "Equal access.",
            "permissions": "Ask participants.",
            "suggested_thresholds": "None."
        }
    })
}

#[test]
fn selection_is_a_bounded_set_of_known_ids_with_no_tool_or_path_language() {
    let lab = Lab::new();
    let job = lab.request();
    let request = Request::new(Role::Select, &job.inputs.brief, &job.inputs.inventory, &[]);
    let serialized = serde_json::to_string(&request).unwrap();
    assert!(!serialized.contains("never retain this"));
    assert!(!serialized.contains("sha256"));
    assert_eq!(
        request.validate(CHOICE),
        Validation::Selected(vec!["s002".into()])
    );
    assert_eq!(
        request.validate(r#"{"version":1,"ids":[]}"#),
        Validation::Selected(vec![])
    );

    for invalid in [
        r#"{"version":1,"ids":["s001","s001"]}"#,
        r#"{"version":1,"ids":["s003"]}"#,
        r#"{"version":1,"ids":["b.rs"]}"#,
        r#"{"version":1,"ids":["../b.rs"]}"#,
    ] {
        assert_eq!(request.validate(invalid), Validation::InvalidSelection);
    }

    for invalid in [
        r#"{"version":1,"ids":[],"tool":"read"}"#,
        r#"{"version":1,"ids":[],"ids":["s001"]}"#,
        r#"{"version":2,"ids":[]}"#,
        r#"[1,["s001"]]"#,
        r#"{"version":1,"ids":[]} extra"#,
    ] {
        assert_eq!(request.validate(invalid), Validation::InvalidReply);
    }
}

#[test]
fn offline_provider_fixtures_expect_what_the_selection_rules_decide() {
    let lab = Lab::new();
    let job = lab.request();
    let request = Request::new(Role::Select, &job.inputs.brief, &job.inputs.inventory, &[]);
    let decide = |text: &str| match request.validate(text) {
        Validation::Selected(_) => "selected",
        Validation::InvalidSelection => "invalid_selection",
        Validation::InvalidReply => "invalid_reply",
        Validation::Oversized => "oversized",
        Validation::Proposal | Validation::Clarification | Validation::Failed => "not a selection",
    };
    let replies: Vec<Value> =
        serde_json::from_str(include_str!("../../../../examples/prov-7/replies.json")).unwrap();
    assert!(!replies.is_empty());

    for reply in &replies {
        let text = reply["text"].as_str().unwrap();
        assert_eq!(decide(text), reply["expect"], "{text}");
    }

    let choice = r#"{"version":1,"ids":["s001"]}"#;
    assert_eq!(decide(&format!("{choice:<32768}")), "selected");
    assert_eq!(decide(&format!("{choice:<32769}")), "oversized");
    assert_eq!(decide(&"\u{e9}".repeat(16384)), "invalid_reply");
    assert_eq!(decide(&"\u{e9}".repeat(16385)), "oversized");
}

#[test]
fn a_selection_above_the_limit_fails_even_when_every_id_is_eligible() {
    let lab = Lab::new();

    for i in 0..7 {
        fs::write(lab.project.join(format!("{i}.txt")), "data").unwrap();
    }

    let job = lab.request();
    let inventory = &job.inputs.inventory;
    let request = Request::new(Role::Select, &job.inputs.brief, inventory, &[]);
    let ids: Vec<_> = inventory.entries.iter().map(|e| &e.source.id).collect();
    assert_eq!(ids.len(), 9);
    let choice = |n| request.validate(&json!({"version":1,"ids":ids[..n]}).to_string());
    assert!(matches!(choice(8), Validation::Selected(_)));
    assert_eq!(choice(9), Validation::InvalidSelection);
}

#[test]
fn only_supplied_excerpts_can_ground_a_structurally_complete_proposal() {
    let lab = Lab::new();
    let job = lab.request();
    let request = Request::new(
        Role::Propose,
        &job.inputs.brief,
        &job.inputs.inventory,
        &job.excerpts[1..],
    );
    let valid = proposal();
    assert_eq!(request.validate(&valid.to_string()), Validation::Proposal);
    assert_eq!(request.validate(QUESTION), Validation::Clarification);

    for (pointer, value) in [
        ("/version", json!(0)),
        ("/answer/observations/0/source_id", json!("s001")),
        ("/answer/observations/0/quote", json!("first")),
        ("/answer/observations/0/last", json!(3)),
        ("/answer/observations/0/first", json!(0)),
        ("/answer/observations/0/first", json!(3)),
        ("/answer/observations/0/claim", json!(" ")),
        ("/answer/observations", json!([])),
        (
            "/answer/observations/0",
            json!(["claim", "s002", 2, 2, "second"]),
        ),
        ("/answer/comparisons/0/predictions", json!(["one"])),
        ("/answer/comparisons/0/correctness", json!("")),
        ("/answer/comparisons", json!([])),
        ("/answer/hypotheses", json!(["one", "one"])),
        ("/answer/first_test", json!("x".repeat(1025))),
        ("/answer/resources", json!("bad\u{1b}[D")),
        ("/answer/permissions", json!("spoof\u{202e}")),
    ] {
        let mut changed = valid.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            request.validate(&changed.to_string()),
            Validation::InvalidReply,
            "{pointer}"
        );
    }

    let mut changed = valid.clone();
    changed["answer"]["approve"] = json!(true);
    assert_eq!(
        request.validate(&changed.to_string()),
        Validation::InvalidReply
    );
    let duplicate = QUESTION.replace(r#""why":"#, r#""why":"x","why":"#);
    assert_eq!(request.validate(&duplicate), Validation::InvalidReply);
    assert_eq!(
        request.validate(&QUESTION.replace("Which host?", "  ")),
        Validation::InvalidReply
    );
    assert_eq!(request.validate(&"x".repeat(32769)), Validation::Oversized);
}

#[test]
fn offline_recheck_is_independent_of_reader_order_and_thread_count() {
    let lab = Lab::new();
    let mut job = lab.request();
    let mut journal = lab.admit(&job).unwrap();
    let start = journal.record.accepted_ms;

    for (i, role, text) in [
        (0, Role::Select, CHOICE),
        (1, Role::Propose, &*proposal().to_string()),
    ] {
        journal.record.begin(role, start + i).unwrap();
        journal.save().unwrap();
        let id = journal.record.attempts.last().unwrap().id.clone();
        journal
            .record
            .complete(&id, reply(text), 1, start + i + 1, &mut job.excerpts)
            .unwrap();
        journal.save().unwrap();
    }

    fs::remove_dir_all(&lab.project).unwrap();
    fs::remove_file(lab.home.join("environment.toml")).unwrap();
    let render = || lab.history().unwrap().unwrap().details(&lab.draft);
    let before = render();
    assert!(before.contains("awaiting review"));
    assert!(before.contains("Second occurs later."));
    assert!(!before.contains("never retain this"));
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6).map(|_| scope.spawn(render)).collect();

        for worker in workers.into_iter().rev() {
            assert_eq!(worker.join().unwrap(), before);
        }
    });
}

#[test]
fn a_selected_file_keeps_planning_pending_until_the_planner_settles() {
    use crate::experiment::{desktop::Phase, investigation::research::FailureKind};

    let lab = Lab::new();
    let mut job = lab.request();
    let mut journal = lab.admit(&job).unwrap();
    let _owner = HomeLock::held(&lab.home);
    let start = journal.record.accepted_ms;
    journal.record.begin(Role::Select, start).unwrap();
    let selection = journal.record.attempts[0].id.clone();
    journal
        .record
        .complete(&selection, reply(CHOICE), 1, start + 1, &mut job.excerpts)
        .unwrap();
    journal.save().unwrap();
    let read = || lab.history().unwrap().unwrap().reading().unwrap();
    assert_eq!(read().phase, Phase::Planning);

    journal.record.begin(Role::Propose, start + 2).unwrap();
    let planner = journal.record.attempts[1].id.clone();
    let failure = ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Io("worker I/O failed".into()),
        observation: Observation::default(),
        message: Err(FailureKind::Launch),
    };
    journal
        .record
        .complete(&planner, failure, 1, start + 3, &mut job.excerpts)
        .unwrap();
    journal.save().unwrap();
    let stopped = read();
    assert_eq!(stopped.phase, Phase::Stopped);
    assert!(stopped.detail.contains("No prompt was sent"));
}

#[test]
fn a_late_selection_is_accounted_for_but_never_releases_another_call() {
    let lab = Lab::new();
    let mut job = lab.request();
    let mut journal = lab.admit(&job).unwrap();
    let record = &mut journal.record;
    record.begin(Role::Select, record.accepted_ms).unwrap();
    let id = record.attempts[0].id.clone();
    record
        .complete(&id, reply(CHOICE), 1, record.deadline_ms, &mut job.excerpts)
        .unwrap();
    assert_eq!(record.stop, Some(record::Stop::Expired));
    assert!(!record.held());
    assert!(record.next().is_none());
    record.verify().unwrap();
    record.stop = None;
    assert!(record.verify().is_err());
}
