//! Change inner identities, report bytes and the outer checksum. Only
//! replaying the decision from its original inputs should detect these edits.

use super::*;
use crate::experiment::investigation::research::{
    Attempt, Completion, Disposition, Proposal, Request,
};

#[test]
fn copied_history_replays_only_verified_pairs_and_stops_at_each_disagreement() {
    let f = lab();
    let view = settled(&f);
    let tmp = tempdir().unwrap();
    let copy = tmp.path().join("copy");
    copy_files(&f.out, &copy);
    drop(f);

    let record = status_json(
        command(tmp.path(), "cli")
            .env("PATH", "")
            .env("THO_TEST_ARGS", "tho verify copy --json")
            .output()
            .unwrap(),
    );
    assert_eq!(record["investigation"]["turns"], view["turns"]);
    assert_eq!(record["investigation"]["finding"], view["finding"]);
    assert!(!tmp.path().join(".tho").exists());

    for count in 2..=10 {
        let mut invoked = vec![];
        let result = replay_with(&copy, |_, step| {
            invoked.push(step);
            let raw = fs::read_to_string(copy.join(format!("{}.stdout", step.name()))).unwrap();

            if invoked.len() == count {
                return success(&raw.replace(r#""actual":["#, r#""actual":[99,"#));
            }

            success(&raw)
        });

        assert_eq!(invoked, Step::CHALLENGE[..count.min(9)]);
        assert_eq!(result.is_ok(), count == 10);
    }
}

#[test]
fn fresh_workers_must_cite_each_match_and_cannot_revise_claims_or_add_actions() {
    let f = lab();
    let view = settled(&f);
    let turn = &view["turns"][1];
    let request: Request = serde_json::from_value(turn["request"].clone()).unwrap();
    let accept = |text: &str| Proposal::read(text, &request).is_ok();
    let answer = &view["finding"]["decisions"][1]["proposal"];
    let text = answer.to_string();
    assert!(accept(&text));

    for (path, value) in [
        (
            "/parent",
            view["turns"][0]["request"]["history"]["parent"].clone(),
        ),
        ("/citations", json!([answer["citations"][0]])),
        ("/citations/1/first_difference", json!(0)),
        ("/citations/0/first_difference", Value::Null),
        ("/citations/1/probe", json!("start")),
        ("/explanations/0/id", json!("first")),
        ("/explanations/0/id", json!("other")),
        (
            "/explanations/0/predictions",
            turn["request"]["history"]["survivor"]["predictions"].clone(),
        ),
        ("/explanations/0/predictions/1/probe", json!("right")),
        (
            "/explanations/0/predictions",
            json!([answer["explanations"][0]["predictions"][0]]),
        ),
        (
            "/explanations",
            json!([answer["explanations"][0], answer["explanations"][0]]),
        ),
    ] {
        let mut edited = answer.clone();
        *edited.pointer_mut(path).unwrap() = value;
        assert!(!accept(&edited.to_string()), "{path}");
    }

    let mut action = answer.clone();
    action["action"] = json!("run");
    assert!(!accept(&action.to_string()));
    assert!(!accept(&text.replacen(
        r#""id":"rival""#,
        r#""id":"rival","\u0069d":"rival""#,
        1
    )));
    assert!(!accept(&text.replacen(
        r#""probe":"left""#,
        r#""probe":"left","probe":"left""#,
        1
    )));
    assert!(!accept(&format!("{text:<32769}")));
    assert!(accept(&format!("{text:<32768}")));
    f.calls(CALLS);
}

#[test]
fn malformed_and_failed_later_turns_keep_the_rejection_but_prevent_replay() {
    for (stage, index, reason, count) in [
        ("challenge", 1, "invalid_proposal", 7),
        ("reopen", 2, "invalid_proposal", 10),
        ("reopen", 2, "worker_failed", 10),
    ] {
        let f = lab();

        if reason == "worker_failed" {
            fs::write(f.root.path().join(stage), "invalid envelope\n").unwrap();
        } else {
            let mut invalid = answers()[index].clone();
            invalid["citations"][1]["first_difference"] = json!(0);
            reply(&f, stage, &invalid);
        }

        let view = settled(&f);
        assert_eq!(view["finding"]["stop_reason"], reason);
        assert_eq!(
            view["finding"]["decisions"].as_array().unwrap().len(),
            index
        );
        assert_eq!(view["result"], "unresolved");
        assert!(!view["latest"].as_str().unwrap().contains("pending"));
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(&CALLS[..count]);
    }
}

fn replace_completion(turn: &mut Value, edit: impl FnOnce(&mut Completion)) -> String {
    let mut attempt: Attempt = serde_json::from_value(turn.clone()).unwrap();
    let mut done = attempt.completion.take().unwrap();
    edit(&mut done);
    let fresh = Completion::new(
        &attempt,
        done.elapsed_ms,
        done.finished_unix_ms,
        done.status,
        done.observation,
        done.disposition,
    )
    .unwrap();
    turn["completion"] = json!(fresh);
    fresh.response_id
}

fn reject_with_report(f: &Fixture, review: &Review, base: &Saved, record: &Value, expected: &str) {
    let edited = serde_json::from_value(record.clone()).unwrap();
    let report = review.report(&base.experiment, &edited).unwrap();
    f.replace_record(record);
    fs::write(f.out.join("report.txt"), report).unwrap();
    let reason = verify(&f.out, true).unwrap_err().to_string();
    assert!(reason.contains(expected), "{reason}");
    assert_eq!(refuse_before_execution(&f.out), reason);
}

#[test]
fn impossible_protocol_and_model_exits_fail_even_with_new_response_ids() {
    for (stream, kind) in [
        ("broken\n".into(), "protocol"),
        (events("{}").replace("test-model", "other-model"), "model"),
    ] {
        let f = lab();
        fs::write(f.root.path().join("challenge"), stream).unwrap();
        let view = settled(&f);
        assert_eq!(
            view["turns"][1]["completion"]["disposition"]["failed"],
            kind
        );
        let base = Saved::open(&f.out).unwrap();
        let review = Review::saved(&base).unwrap();

        for status in [Status::Exit(2), Status::Signal(9)] {
            let mut record = f.record();
            replace_completion(&mut record["investigation"]["turns"][1], |done| {
                done.status = status
            });
            reject_with_report(&f, &review, &base, &record, "inconsistent research attempt");
        }

        f.calls(&CALLS[..7]);
    }
}

#[test]
fn quota_authentication_and_refusal_can_precede_a_nonzero_exit() {
    for (message, kind) in [
        ("quota exhausted", "quota"),
        ("authentication error", "unauthenticated"),
        ("request refused", "refused"),
    ] {
        let f = setup("narrow");
        let event = json!({"type":"error","message":message});
        fs::write(f.root.path().join("reply"), format!("{event}\n")).unwrap();
        File::create(f.root.path().join("fail")).unwrap();
        let view = complete(&f);
        let completion = &view["research"]["completion"];
        assert_eq!(completion["status"], json!({"exit":7}));
        assert_eq!(completion["disposition"]["failed"], kind);
        f.calls(RESEARCHED);
    }
}

#[test]
fn substitution_of_a_reply_an_observation_or_a_frozen_prediction_is_detected() {
    let f = lab();
    settled(&f);
    let base = Saved::open(&f.out).unwrap();
    let review = Review::saved(&base).unwrap();
    let original = f.record();

    for (path, value) in [
        (
            "/turns/2/request/history/observations/0/actual",
            json!([21]),
        ),
        (
            "/turns/2/request/history/survivor/predictions/0/output",
            json!([42]),
        ),
        (
            "/turns/2/request/history/eliminated/0/first_difference",
            json!(1),
        ),
        (
            "/turns/2/parent_attempt_id",
            original["attempts"][2]["id"].clone(),
        ),
        ("/turns/1/previous_response_id", json!("c".repeat(64))),
        ("/turns/2/request/remaining_probes", json!(2)),
        ("/turns/1", original["investigation"]["turns"][0].clone()),
        ("/turns/2/started_unix_ms", json!(0)),
    ] {
        let mut record = original.clone();
        *record["investigation"].pointer_mut(path).unwrap() = value;
        f.replace_record(&record);
        let error = verify(&f.out, true).expect_err(path).to_string();
        assert!(!error.contains("report.txt"), "{error}");
        assert_eq!(refuse_before_execution(&f.out), error);
    }

    for swap in [true, false] {
        let mut record = original.clone();
        let evidence = &mut record["investigation"];
        let earlier = evidence["turns"][1]["completion"]["disposition"]["accepted"]["answer"]
            .as_str()
            .unwrap()
            .to_owned();
        let fresh = replace_completion(&mut evidence["turns"][2], |done| {
            if swap {
                done.disposition = Disposition::Accepted { answer: earlier };
            } else {
                done.elapsed_ms += 1;
            }
        });
        let decision = &mut evidence["finding"]["decisions"][2];
        decision["response_id"] = json!(fresh);
        decision["selection"]["response_id"] = json!(fresh);

        if !swap {
            decision["proposal"]["explanations"][0]["predictions"][0]["output"] = json!([45]);
            decision["selection"]["predictions"]["last"] = json!([45]);
        }

        reject_with_report(
            &f,
            &review,
            &base,
            &record,
            if swap {
                "inconsistent research attempt"
            } else {
                "recorded finding"
            },
        );
    }

    f.calls(CALLS);
}

#[test]
fn tied_scores_do_not_allow_a_different_choice_even_before_any_new_capture() {
    let f = lab();
    let mut owner = f.serve("research-committed-2");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("research-committed-2");
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    owner.release();
    f.wait_state(id, "cancelled");
    owner.stop(&f);
    let base = Saved::open(&f.out).unwrap();
    let review = Review::saved(&base).unwrap();
    let mut record = f.record();
    let evidence = &mut record["investigation"];
    let fresh = replace_completion(&mut evidence["turns"][1], |done| done.elapsed_ms += 1);
    let choice = &mut evidence["finding"]["decisions"][1];
    assert_eq!(choice["largest_groups"], json!({"right":1,"tail":1}));
    choice["response_id"] = json!(fresh);
    let selection = &mut choice["selection"];
    selection["response_id"] = json!(fresh);
    selection["probe"] = json!("tail");
    selection["input"] = json!([4]);
    selection["predictions"] = json!({"first":[41],"rival":[40]});
    reject_with_report(&f, &review, &base, &record, "recorded finding");
    f.calls(&CALLS[..7]);
}

#[test]
fn recovery_rebuilds_all_committed_decisions_before_accepting_the_last_pair() {
    let f = lab();
    let point = "research-committed-3";
    let mut owner = f.serve(point);
    start(&f);
    owner.checkpoint(point);
    owner.crash();
    let mut original = String::new();

    for (path, changed) in [
        ("/decisions/0/selection/predictions/first", json!([22])),
        ("/decisions/1/largest_groups/right", json!(2)),
        ("/decisions/2/incumbent", json!("other")),
        (
            "/turns/2/request/history/observations/1/actual",
            json!([44]),
        ),
        ("/turns/1/previous_response_id", json!("a".repeat(64))),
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
    f.calls(&CALLS[..10]);
}
