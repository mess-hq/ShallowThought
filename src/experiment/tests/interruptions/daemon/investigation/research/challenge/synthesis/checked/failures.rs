//! A refused check and an authentication error returned by a paid process
//! are different histories, including when both processes exit successfully.

use super::*;

fn error(code: u16) -> Value {
    let mut event = native(Value::Null);
    event["api_error_status"] = json!(code);
    event["is_error"] = json!(true);
    event["result"] = json!("private native error");
    event["usage"]
        .as_object_mut()
        .unwrap()
        .remove("cache_creation_input_tokens");
    event
}

fn partial(done: &Value) {
    assert_eq!(done["delivery"], "model_started");
    let obs = &done["observation"];
    assert_eq!(obs["observed_model"], "claude-sonnet-4-6");
    assert_eq!(obs["estimated_cost_usd"], 0.03125);
    let usage = &obs["usage"];
    assert!(usage["input_tokens"].is_null());
    assert_eq!(usage["uncached_input_tokens"], 7);
    assert_eq!(usage["cached_input_tokens"], 4);
    assert!(usage["cache_write_input_tokens"].is_null());
    assert_eq!(usage["output_tokens"], 8);
}

#[test]
fn login_refusal_and_post_send_authentication_error_are_distinct() {
    for (phase, stage, count) in [("research", "propose", 4), ("synthesis", "synthesis", 19)] {
        for sent in [true, false] {
            let f = fixture_for("brief");

            if sent {
                write(&f, stage, error(401));
            } else {
                File::create(f.root.path().join(format!("reject-{phase}"))).unwrap();
            }

            let view = done(&f);

            let turn = if stage == "propose" {
                assert_eq!(view["result"], "unresolved");
                &view["turns"][0]
            } else {
                assert_eq!(view["result"], "rejected");
                attempt(&view)
            };

            let done = &turn["completion"];
            assert_eq!(done["disposition"]["failed"], "unauthenticated", "{done}");

            if sent {
                partial(done);
                assert!(details(&f).contains("model process started"));
            } else {
                assert_eq!(done["delivery"], "login_unconfirmed");
                assert_eq!(done["observation"], json!({"usage":null}));
                assert!(details(&f).contains("login unconfirmed, no prompt sent"));
            }

            for text in [
                f.file("record.json"),
                f.file("report.txt"),
                details(&f),
                view.to_string(),
            ] {
                assert!(!text.contains("private native error"));
                assert!(!text.contains("private login marker"));
                assert!(!text.contains("private diagnostic marker"));
            }

            f.calls(&FULL[..count + if sent { 2 } else { 0 }]);
        }
    }
}

#[test]
fn earlier_decisions_survive_a_failed_challenge_or_reopening() {
    for (stage, index, kind, count) in
        [("challenge", 1, "quota", 11), ("reopen", 2, "protocol", 16)]
    {
        let f = fixture_for("brief");

        if kind == "quota" {
            write(&f, stage, error(429));
        } else {
            fs::write(f.root.path().join(stage), "private invalid stream\n").unwrap();
        }

        let view = done(&f);
        assert_eq!(view["result"], "rejected");
        let finding = &view["finding"];
        assert_eq!(finding["incomplete"], json!({"stage":stage, "reason":kind}));
        assert_eq!(finding["decisions"].as_array().unwrap().len(), index);
        assert_eq!(
            finding["survivors"],
            json!([if index == 1 { "first" } else { "rival" }])
        );
        assert_eq!(
            view["synthesis"]["state"]["skipped"]["reason"],
            "incomplete"
        );
        let failed = &view["turns"][index]["completion"];
        assert_eq!(failed["delivery"], "model_started");
        assert_eq!(failed["disposition"]["failed"], kind);

        if kind == "quota" {
            partial(failed);
        }

        assert!(summary(&f).contains(&format!("INCOMPLETE   {stage}")));
        assert_eq!(replay_steps(&f.out).len(), 3 + 2 * index);
        assert!(!f.file("record.json").contains("private invalid stream"));
        f.calls(&FULL[..count]);
    }
}

#[test]
fn optional_interpretation_cannot_change_a_committed_assessment() {
    for outcome in ["quota", "model", "malformed", "citation", "abstained"] {
        let f = fixture_for("brief");
        let mut event = native(answer());

        match outcome {
            "quota" => event = error(429),
            "model" => event["model"] = json!("claude-opus-4-6"),
            "malformed" => event["structured_output"] = json!({"unexpected":true}),
            "citation" => event["structured_output"]["citations"][2] = json!("matched(rival,left)"),
            _ => {
                event["structured_output"] = json!({"version":1, "parent":"PARENT",
                "answer":"", "abstention":"More evidence is needed.", "citations":[], "suggestion":null})
            }
        }

        write(&f, "synthesis", event);
        let mut owner = f.serve("synthesis-ready");
        let id = begin(&f);
        owner.checkpoint("synthesis-ready");
        let before = f.snapshot();
        owner.release();
        let view = f.wait_state(&id, "finished");
        owner.stop(&f);
        assert_eq!(view["finding"], before["finding"]);
        assert_eq!(view["result"], "rejected");
        let done = &attempt(&view)["completion"];
        let disposition = &done["disposition"];

        match outcome {
            "quota" => {
                assert_eq!(disposition["failed"], "quota");
                partial(done);
            }
            "model" => {
                assert_eq!(disposition["failed"], "model");
                assert_eq!(done["observation"]["observed_model"], "claude-opus-4-6");
            }
            "abstained" => assert!(disposition["abstained"].is_object()),
            _ => assert_eq!(disposition["invalid"]["problem"], outcome),
        }

        assert!(summary(&f).contains("Worker claim"));
        assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
        f.calls(FULL);
    }
}
