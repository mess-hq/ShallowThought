//! Rebuild both the public evidence and the private dispatch prefix.

use super::super::bounds::wide_handoff;
use super::super::integrity::{reject_with_report, replace_completion};
use super::*;
use crate::experiment::investigation::research::{Disposition, Request};

#[test]
fn the_same_public_parent_allows_a_cited_stop_or_test_and_nothing_else() {
    let f = adaptive();
    let view = finish_run(&f);
    let request: Request = serde_json::from_value(view["turns"][1]["request"].clone()).unwrap();
    let answer = &view["finding"]["decisions"][1]["direction"];

    let accepts = |text: String| {
        matches!(
            Disposition::check(text, &request),
            Disposition::Accepted { .. }
        )
    };

    assert!(accepts(answer.to_string()));
    let mut halt = answer.clone();
    halt["action"] = json!("stop");
    assert!(accepts(halt.to_string()));

    for (key, value) in [
        ("/action", json!("ask_rival")),
        (
            "/parent",
            view["turns"][2]["request"]["history"]["parent"].clone(),
        ),
        ("/citations", json!([answer["citations"][0]])),
        ("/citations/0/probe", json!("left")),
        ("/citations/0/first_difference", Value::Null),
        ("/citations/1/first_difference", json!(0)),
        ("/reason", json!("  ")),
        ("/reason", json!("a\nb")),
        ("/reason", json!("é".repeat(129))),
        ("/reason", json!("bad\u{202e}")),
    ] {
        let mut edited = answer.clone();
        *edited.pointer_mut(key).unwrap() = value;
        assert!(!accepts(edited.to_string()), "{key}");
    }

    halt["probe"] = json!("right");
    assert!(!accepts(halt.to_string()));
    let text = answer.to_string();
    assert!(accepts(format!("{text:<4096}")));
    assert!(!accepts(format!("{text:<4097}")));
    assert!(!accepts(text.replacen(
        "\"action\":",
        r#""\u0061ction":"stop","action":"#,
        1
    )));
    f.calls(PATH);
}

#[test]
fn invalid_directions_and_unfalsifiable_rivals_stop_before_dispatch() {
    let mut stale = direction("test_existing", &["start", "left"]);
    stale["parent"] = json!("0".repeat(64));
    let mut bad_citation = direction("ask_rival", &["start", "left", "right"]);
    bad_citation["citations"][2]["first_difference"] = json!(0);
    let history = &["start", "left", "right"];
    for (stage, answer, accepted, calls) in [
        ("direct", stale, 1, 7),
        ("direct", direction("ask_rival", &["start", "left"]), 1, 7),
        ("next", bad_citation, 2, 10),
        ("next", direction("test_existing", history), 2, 10),
        ("rival", proposal(history, &[("other", &[41])]), 3, 11),
        ("rival", proposal(history, &[("new", &[40])]), 3, 11),
        ("rival", proposal(history, &[("new", &[])]), 3, 11),
        ("rival", proposal(history, &[]), 3, 11),
    ] {
        let f = adaptive();
        reply(&f, stage, &answer);
        let view = finish_run(&f);
        let finding = &view["finding"];
        assert_eq!(finding["decisions"].as_array().unwrap().len(), accepted);
        assert_eq!(
            finding["stop_reason"],
            if stage == "rival" {
                "invalid_proposal"
            } else {
                "invalid_direction"
            }
        );
        assert_eq!(finding["correctness"], "rejected");
        assert_eq!(view["result"], "unresolved");
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(&PATH[..calls]);
    }
}

#[test]
fn quota_failure_or_abstention_after_a_test_preserves_the_original_rejection() {
    for (stage, attempt, calls) in [("direct", 1, 7), ("rival", 3, 11)] {
        let f = adaptive();
        let root = f.root.path();
        let event = json!({"type":"error","message":"quota exhausted"});
        fs::write(root.join(stage), format!("{event}\n")).unwrap();
        File::create(root.join(format!("{stage}.fail"))).unwrap();
        let view = finish_run(&f);
        let finding = &view["finding"];
        assert_eq!(view["result"], "rejected");
        assert_eq!(
            finding["stop_reason"],
            if stage == "direct" {
                "director_failed"
            } else {
                "worker_failed"
            }
        );
        assert_eq!(
            finding["incomplete"],
            json!({"stage":stage,"reason":"quota"})
        );
        assert_eq!(finding["decisions"].as_array().unwrap().len(), attempt);
        assert_eq!(
            view["turns"][attempt]["completion"]["disposition"]["failed"],
            "quota"
        );
        let text = summary(&f);
        assert!(text.contains("INCOMPLETE") && text.contains("quota exhausted"));
        let mut steps = vec![];
        replay_with(&f.out, |_, step| {
            steps.push(step);
            success(&f.file(&format!("{}.stdout", step.name())))
        })
        .unwrap();
        assert_eq!(steps, Step::CHALLENGE[..calls - attempt - 1]);
        f.calls(&PATH[..calls]);
    }

    let f = adaptive();
    let mut abstention = proposal(&["start", "left", "right"], &[]);
    abstention["abstention"] = json!("No other rule predicts a different output.");
    reply(&f, "rival", &abstention);
    let view = finish_run(&f);
    assert_eq!(view["finding"]["stop_reason"], "abstained");
    assert_eq!(view["finding"]["survivors"], json!(["first"]));
    assert_eq!(view["result"], "rejected");
    assert!(summary(&f).contains("No other rule"));
    f.calls(&PATH[..11]);
}

#[test]
fn editing_a_decision_and_its_response_id_and_report_cannot_change_the_menu() {
    let f = adaptive();
    finish_run(&f);
    let original = f.record();
    let base = Saved::open(&f.out).unwrap();
    let review = Review::saved(&base).unwrap();

    for (path, changed) in [
        ("/parent", json!("0".repeat(64))),
        ("/action", json!("ask_rival")),
        ("/citations/1/first_difference", json!(0)),
        ("/reason", json!("")),
    ] {
        let mut record = original.clone();
        let evidence = &mut record["investigation"];
        let choice = &mut evidence["finding"]["decisions"][1];
        *choice["direction"].pointer_mut(path).unwrap() = changed;
        let answer = choice["direction"].to_string();
        let fresh = replace_completion(&mut evidence["turns"][1], |done| {
            done.disposition = Disposition::Accepted { answer };
        });
        let choice = &mut evidence["finding"]["decisions"][1];
        choice["response_id"] = json!(fresh);
        choice["selection"]["response_id"] = json!(fresh);
        evidence["turns"][2]["previous_response_id"] = json!(fresh);
        reject_with_report(&f, &review, &base, &record, "inconsistent research attempt");
    }

    f.calls(PATH);
}

#[test]
fn a_resealed_private_journal_must_reproduce_the_entire_prefix() {
    let f = adaptive();
    let point = "research-committed-4";
    let mut owner = f.serve(point);
    start(&f);
    owner.checkpoint(point);
    owner.crash();
    let mut original = String::new();

    for (path, changed) in [
        ("/decisions/1/selection/predictions/first", json!([22])),
        ("/decisions/1/largest_groups/right", json!(2)),
        ("/decisions/2/incumbent", json!("other")),
        ("/turns/1/charge/role", json!("worker")),
        ("/turns/2/charge/attempt", json!(1)),
        (
            "/turns/2/request/history/limits/remaining_worker_attempts",
            json!(2),
        ),
        (
            "/turns/1/request/history/menu/survivors/first/right",
            json!([99]),
        ),
        (
            "/turns/3/request/history/survivor/predictions/0/output",
            json!([42]),
        ),
        ("/turns/3/previous_response_id", json!("a".repeat(64))),
    ] {
        f.rewrite_journal(|text| {
            if original.is_empty() {
                original = text.to_owned();
            }

            let mut journal: Value = serde_json::from_str(&original).unwrap();
            *journal.pointer_mut(path).unwrap() = changed;
            journal.to_string()
        });
        assert!(Store::open(&f.out, true).is_err(), "{path}");
        assert!(Store::open(&f.out, false).is_err(), "{path}");
    }

    f.rewrite_journal(|_| original);
    assert_eq!(f.snapshot()["required"], "reopen-baseline");
    f.calls(&PATH[..11]);
}

// Keep clock, parent, request and observations identical. Change only
// the action in an in-memory copy and ask the production owner to decide.
#[test]
fn changing_only_the_action_at_the_same_parent_removes_the_pending_pair() {
    let f = adaptive();
    let point = "research-committed-2";
    let mut owner = f.serve(point);
    start(&f);
    owner.checkpoint(point);
    owner.crash();

    let store = Store::open(&f.out, true).unwrap();
    let contract = store.material.contract();
    let mut journal = store.journal.clone();
    let before = Review::journal(&journal, contract).unwrap();
    assert_eq!(before.required(), Some(Step::ChallengeBaseline));

    let mut turn = json!(journal.turns[1]);
    replace_completion(&mut turn, |done| {
        let Disposition::Accepted { answer } = &mut done.disposition else {
            panic!("fixture director was not accepted")
        };
        *answer = answer.replace("test_existing", "stop");
    });
    journal.turns[1] = serde_json::from_value(turn).unwrap();
    let finding = Review::choices(&journal, contract).unwrap();
    assert_eq!(json!(finding.stop_reason), "director_stopped");
    assert_eq!(finding.survivors, ["also", "first"]);
    assert_eq!(finding.observations, before.finding().unwrap().observations);
    journal.decisions = finding.decisions;
    assert!(
        Review::journal(&journal, contract)
            .unwrap()
            .required()
            .is_none()
    );
    f.calls(&PATH[..7]);
}

#[test]
fn a_failure_code_from_another_role_is_not_a_valid_director_receipt() {
    let f = adaptive();
    reply(&f, "direct", &direction("ask_rival", &["start", "left"]));
    let view = finish_run(&f);
    assert_eq!(view["finding"]["stop_reason"], "invalid_direction");
    let base = Saved::open(&f.out).unwrap();
    let review = Review::saved(&base).unwrap();
    let mut record = f.record();
    replace_completion(&mut record["investigation"]["turns"][1], |done| {
        let mut disposition = json!(done.disposition);
        assert_eq!(disposition["invalid"]["problem"], "action");
        disposition["invalid"]["problem"] = json!("redundant");
        done.disposition = serde_json::from_value(disposition).unwrap();
    });
    reject_with_report(&f, &review, &base, &record, "inconsistent research attempt");
    f.calls(&PATH[..7]);
}

#[test]
fn the_only_continuation_must_fit_before_offering_a_director_turn() {
    let history = &["start", "left"];
    let mut abstention = proposal(history, &[]);
    abstention["abstention"] = json!("No distinct rival.");

    // Both director requests fit. Only the smaller case has room for
    // the rival worker's instructions and the full incumbent claim.
    for (width, fits) in [(2250, true), (2350, false)] {
        let f = adaptive();
        wide_handoff(&f, "adaptive-v1", width, 0);
        reply(&f, "direct", &direction("ask_rival", history));
        reply(&f, "rival", &abstention);
        let view = finish_run(&f);
        assert_eq!(view["finding"]["correctness"], "rejected");
        assert_eq!(view["finding"]["survivors"], json!(["first"]));

        if fits {
            assert_eq!(view["finding"]["stop_reason"], "abstained");
            assert_eq!(view["turns"].as_array().unwrap().len(), 3);
            let request = &view["turns"][2]["request"];
            assert_eq!(request["history"]["stage"], "rival");
            assert!(request.to_string().len() <= 96 * 1024);
            let mut calls = PATH[..7].to_vec();
            calls.push("research");
            f.calls(&calls);
        } else {
            assert_eq!(view["finding"]["stop_reason"], "request_limit");
            assert_eq!(view["turns"].as_array().unwrap().len(), 1);
            assert!(!f.root.path().join("direct.stdin").exists());
            assert_eq!(view["result"], "unresolved");
            f.calls(&PATH[..6]);
        }
    }
}

#[test]
fn a_large_projection_stops_before_a_director_intent_without_truncating_the_rows() {
    let f = adaptive();
    wide_handoff(&f, "adaptive-v1", 1900, 7);
    let view = finish_run(&f);
    assert_eq!(view["finding"]["stop_reason"], "request_limit");
    assert_eq!(view["finding"]["survivors"], json!(["first"]));
    assert_eq!(view["turns"].as_array().unwrap().len(), 1);
    assert_eq!(view["result"], "unresolved");
    assert_eq!(view["finding"]["correctness"], "rejected");
    assert!(summary(&f).contains("exceeded the byte limit"));
    f.calls(&PATH[..6]);
}
