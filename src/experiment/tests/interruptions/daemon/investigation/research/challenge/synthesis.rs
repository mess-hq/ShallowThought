//! Use the ordinary challenge fixture. Only the opt-in and final response
//! differ. The log observes every child independently of saved evidence.

mod bounds;
mod checked;
mod deadline;
mod failures;
mod integrity;
mod lifecycle;

use super::*;

fn enabled() -> Fixture {
    let f = lab();
    enable(&f);
    f
}

fn enable(f: &Fixture) {
    let campaign = f.root.path().join("source/choose.toml");
    let original = fs::read_to_string(&campaign).unwrap();
    fs::write(campaign, format!("{original}\nsynthesis='brief-v1'\n")).unwrap();
    let double = format!("{DOUBLE_SETUP}{CHALLENGE}")
        .replace("printf 'research\\n' >> \"$PATH/calls\"", "")
        .replace(
            "case \"$stage\" in",
            r#"case "$stage" in
    synthesis) printf 'synthesis\n' >> "$PATH/calls" ;;
    *) printf 'research\n' >> "$PATH/calls" ;;
esac
case "$stage" in"#,
        );
    fs::write(f.root.path().join("research-double"), double).unwrap();
    reply(f, "synthesis", &answer());
}

fn answer() -> Value {
    json!({
        "version":1, "parent":"PARENT", "abstention":"",
        "answer":"The change may be limited to the first input. The rival fits both later checks.",
        "citations":["observed(start)", "contradicted(first,right)", "matched(rival,tail)"],
        "suggestion":{"check":"Trace the input before the first call.",
            "uncertainty":"Does it enter the same branch as the other cases?",
            "citations":["observed(start)", "matched(rival,tail)"]}
    })
}

fn completed(f: &Fixture) -> Value {
    let mut owner = f.serve("");
    let receipt = start(f);
    let view = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    owner.stop(f);
    let record = f.record();
    assert_eq!(record["version"], 9);

    for key in ["finding", "turns", "synthesis"] {
        assert_eq!(record["investigation"][key], view[key]);
    }

    assert_eq!(
        record,
        serde_json::from_str::<Value>(&verify(&f.out, true).unwrap()).unwrap()
    );
    view
}

fn all_calls(f: &Fixture) {
    f.calls(&[CALLS, &["synthesis"]].concat());
}

fn attempt(view: &Value) -> &Value {
    &view["synthesis"]["state"]["attempt"]
}

#[test]
fn final_worker_is_bound_to_tested_predictions_and_the_terminal_capture() {
    let f = enabled();
    let view = completed(&f);
    all_calls(&f);
    assert_eq!(view["result"], "rejected");
    assert_eq!(view["finding"]["survivors"], json!(["rival"]));
    assert_eq!(view["finding"]["stop_reason"], "reopen_limit");
    let attempt = attempt(&view);
    assert_eq!(attempt["parent_attempt_id"], view["completed"][8]["id"]);
    assert_eq!(attempt["requested_model"], "test-model");
    assert_eq!(attempt["billed_cost"], "unknown");
    let done = &attempt["completion"];
    assert_eq!(done["observation"]["observed_model"], "test-model");
    assert_eq!(done["observation"]["usage"]["output_tokens"], 76);
    assert!(
        done["disposition"]["accepted"]["reply"].is_string(),
        "{done}"
    );
    check_handoff(&f, &view);
    check_views(&f);
}

fn check_handoff(f: &Fixture, view: &Value) {
    let attempt = attempt(view);
    let root = f.root.path();
    let raw = fs::read(root.join("synthesis.stdin")).unwrap();
    assert_eq!(attempt["request_sha256"], bundle::digest(&raw));
    let request: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(request["observations"][2]["matched_reference"], true);
    assert_eq!(
        request["observations"][2]["tests"][0]["fact"],
        "contradicted(first,right)"
    );
    assert_eq!(
        request["required"],
        json!(["observed(start)", "contradicted(first,right)"])
    );
    assert_eq!(request["survivors"], view["finding"]["survivors"]);

    for private in [
        "narrow",
        "private",
        "source/tho.toml",
        "test-model",
        "matched(rival,left)",
        view["run_id"].as_str().unwrap(),
        attempt["id"].as_str().unwrap(),
    ] {
        assert!(!std::str::from_utf8(&raw).unwrap().contains(private));
    }

    assert_eq!(
        fs::read_to_string(root.join("files")).unwrap(),
        "response.schema.json\n".repeat(4)
    );
}

fn check_views(f: &Fixture) {
    assert!(f.file("report.txt").contains("Synthesis    brief-v1"));
    assert!(!f.file("record.json").contains("private diagnostic marker"));
    let text = summary(f);
    assert!(
        text.contains("3 research attempts · 1 synthesis attempt"),
        "{text}"
    );
    assert!(text.contains("84 input, 304 output"));
    assert!(text.contains("Worker interpretation · root cause unconfirmed"));
    assert!(text.contains("Suggested check from the worker"));
    assert!(text.contains("[start, right, tail]"));
    assert!(!text.contains("Worker claim"));
    let more = details(f);
    assert!(more.contains("Worker claim \"Claim rival.\""));
    assert!(more.contains("contradicted(first,right) → check 3"));
    assert!(more.contains("matched(rival,tail) → check 4"));
    assert_eq!(more.matches("Trace the input").count(), 1);
    verification::check_views(&f.out);
}

fn replay_steps(path: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    replay_with(path, |_, step| {
        steps.push(step);
        success(&fs::read_to_string(path.join(format!("{}.stdout", step.name()))).unwrap())
    })
    .unwrap();
    steps
}

#[test]
fn a_v8_approval_or_missing_grant_spends_nothing() {
    let f = lab();
    let old = args(&f);
    enable(&f);
    let current = args(&f);
    assert_ne!(old, current);
    let mut owner = f.serve("");
    finish(&mut f.client(&old), "matching investigation plan ID");
    finish(
        &mut f.client(&current.replace("--allow-provider codex ", "")),
        "--allow-provider",
    );
    assert!(!f.database().exists());
    f.calls(&[]);
    owner.stop(&f);
}

#[test]
fn verified_results_do_not_depend_on_the_optional_worker() {
    let f = lab();
    let original = settled(&f);
    let expected = replay_steps(&f.out);
    assert_eq!(expected, Step::CHALLENGE);
    f.calls(CALLS);

    let facts = |frame: &Value| {
        let mut finding = frame["finding"].clone();

        // Research parents include the time remaining at handoff, and
        // response IDs also bind the plan and run. Compare all other fields.
        for choice in finding["decisions"].as_array_mut().unwrap() {
            choice["response_id"] = Value::Null;
            choice["proposal"]["parent"] = Value::Null;
            choice["selection"]["response_id"] = Value::Null;
        }

        finding
    };

    for outcome in ["accepted", "abstained", "invalid", "failed"] {
        let f = enabled();

        match outcome {
            "abstained" => reply(
                &f,
                "synthesis",
                &json!({"version":1, "parent":"PARENT",
              "abstention":"The measurements do not distinguish causes.", "answer":"",
              "citations":[], "suggestion":null}),
            ),
            "invalid" => {
                let mut message = answer();
                message["citations"][2] = json!("matched(rival,left)");
                reply(&f, "synthesis", &message);
            }
            "failed" => {
                File::create(f.root.path().join("synthesis.fail")).unwrap();
            }
            _ => {}
        }

        let view = completed(&f);
        let done = &attempt(&view)["completion"];
        assert!(done["disposition"].get(outcome).is_some(), "{done}");
        assert_eq!(view["result"], original["result"]);
        assert_eq!(facts(&view), facts(&original));
        assert_eq!(replay_steps(&f.out), expected);
        let text = summary(&f);

        if outcome != "accepted" {
            assert!(
                text.contains("Worker claim") && text.contains("Claim rival."),
                "{text}"
            );
            assert!(!text.contains("Worker interpretation") && !text.contains("Trace the input"));
            assert!(text.contains("Synthesis    "));
            assert!(text.contains("84 input, 304 output"));
        }

        if outcome == "abstained" {
            assert!(details(&f).contains("The measurements do not distinguish causes."));
        }

        all_calls(&f);
    }
}

#[test]
fn no_synthesis_after_a_match_mutation_abstention_or_unfinished_research() {
    for (case, reason, count) in [
        ("same", "first_match", 3),
        ("mutation", "mutation", 3),
        ("broken", "unresolved", 6),
        ("abstain", "research_abstained", 7),
        ("incomplete", "incomplete", 7),
        ("unresolved", "unresolved", 4),
    ] {
        let f = enabled();

        match case {
            "abstain" => {
                let mut abstention = proposal(&["start", "left"], &[]);
                abstention["abstention"] = json!("No rival.");
                reply(&f, "challenge", &abstention);
            }
            "incomplete" => fs::write(f.root.path().join("challenge"), "invalid\n").unwrap(),
            "unresolved" => fs::write(f.root.path().join("propose"), "invalid\n").unwrap(),
            _ => fs::write(f.root.path().join("source/impl"), case).unwrap(),
        }

        let view = completed(&f);
        assert_eq!(
            view["synthesis"]["state"]["skipped"]["reason"], reason,
            "{case}"
        );
        assert!(!f.root.path().join("synthesis.stdin").exists());
        let text = summary(&f);
        assert!(text.contains("Synthesis    skipped") && text.contains("0 synthesis attempts"));
        assert_eq!(
            fs::read_to_string(f.root.path().join("calls"))
                .unwrap()
                .lines()
                .count(),
            count
        );

        if reason == "unresolved" {
            assert_eq!(view["result"], "unresolved");
            assert!(refuse_before_execution(&f.out).contains("saved run"));
        } else {
            assert_eq!(
                replay_steps(&f.out).len(),
                view["completed"].as_array().unwrap().len()
            );
        }
    }
}
