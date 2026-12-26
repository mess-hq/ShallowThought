use super::*;

#[test]
fn failed_turns_never_release_a_candidate_or_retry() {
    let f = setup(Codex, false);
    let mut owner = f.serve("");
    let valid = transcript(ORDERED);
    let final_answer = valid[3].clone();
    let terminal = valid[4].clone();
    let cases = [
        (
            "malformed",
            vec![message("not-json"), terminal.clone()],
            "invalid Codex claim",
        ),
        (
            "truncated",
            vec![final_answer.clone(), terminal.clone()],
            "incomplete",
        ),
        (
            "nonzero",
            vec![final_answer.clone(), terminal.clone()],
            "exit 9",
        ),
        (
            "open-pipe",
            vec![final_answer.clone(), terminal.clone()],
            "incomplete output",
        ),
        ("missing", vec![terminal.clone()], "missing Codex proposal"),
        (
            "absent-source",
            vec![message(r#"{"claim":"works"}"#), terminal.clone()],
            "invalid Codex claim",
        ),
        (
            "empty",
            vec![proposal(""), terminal.clone()],
            "empty Codex claim",
        ),
        (
            "bad-file",
            vec![proposal("package other\nfunc main(){}"), terminal.clone()],
            "invalid candidate",
        ),
        (
            "concealed",
            vec![
                proposal(&format!(
                    "{ORDERED}// review\u{1b}[8m hidden\u{1b}[0m\r// overwritten\n"
                )),
                terminal.clone(),
            ],
            "hide code from review",
        ),
        (
            "reordered",
            vec![
                proposal(&format!("{ORDERED}// \u{202e}desrever\u{202c}\n")),
                terminal.clone(),
            ],
            "hide code from review",
        ),
        (
            "array",
            vec![
                message(r#"["works","package main\nfunc dedup() {}"]"#),
                terminal.clone(),
            ],
            "invalid Codex claim",
        ),
        (
            "duplicate",
            vec![final_answer.clone(), final_answer.clone(), terminal.clone()],
            "incomplete",
        ),
        ("unfinished", vec![final_answer.clone()], "incomplete"),
        (
            "conflict",
            vec![
                final_answer.clone(),
                terminal.clone(),
                json!({"type":"turn.failed","error":{"message":"transcript-marker"}}),
            ],
            "failed turn",
        ),
        (
            "repeated-terminal",
            vec![final_answer.clone(), terminal.clone(), terminal.clone()],
            "incomplete",
        ),
        (
            "unknown",
            vec![
                json!({"type":"invented.success","item":final_answer["item"]}),
                terminal.clone(),
            ],
            "incomplete",
        ),
        (
            "conflicting-status",
            vec![
                final_answer.clone(),
                json!({"type":"turn.completed","error":{"message":"invalid"}}),
            ],
            "incomplete",
        ),
        (
            "bad-counts",
            vec![
                final_answer.clone(),
                json!({"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":11,"output_tokens":1}}),
            ],
            "incomplete",
        ),
        (
            "duplicate-claim",
            vec![
                message(
                    r#"{"claim":"one","claim":"two","source":"package main\nfunc dedup() {}"}"#,
                ),
                terminal.clone(),
            ],
            "invalid Codex claim",
        ),
        (
            "unexpected-tool",
            vec![
                json!({"type":"item.completed","item":{"id":"cmd","type":"command_execution"}}),
                final_answer.clone(),
                terminal.clone(),
            ],
            "incomplete",
        ),
        (
            "commentary",
            vec![
                json!({"type":"item.completed","item":{"id":"c","type":"agent_message","phase":"commentary","text":final_answer["item"]["text"]}}),
                terminal.clone(),
            ],
            "missing Codex proposal",
        ),
        (
            "rerouted",
            vec![
                json!({"type":"item.completed","item":{"id":"err","type":"error","message":"model rerouted: test-model -> other"}}),
                final_answer.clone(),
                terminal.clone(),
            ],
            "model switch",
        ),
        (
            "switch",
            vec![
                final_answer.clone(),
                json!({"type":"turn.completed","model":"another-model"}),
            ],
            "different model",
        ),
        (
            "quota",
            vec![
                json!({"type":"turn.failed","error":{"message":"quota exceeded transcript-marker"}}),
            ],
            "quota exhausted",
        ),
        ("auth", vec![], "authentication missing"),
        (
            "refusal",
            vec![json!({"type":"error","message":"request refused transcript-marker"})],
            "worker refused",
        ),
        ("flood", vec![], "output limit"),
        ("flood-err", vec![], "output limit"),
        (
            "oversize-claim",
            vec![
                message(&json!({"claim":"x".repeat(4096),"source":ORDERED}).to_string()),
                terminal.clone(),
            ],
            "claim exceeds",
        ),
    ];

    for (n, (fault, tail, reason)) in cases.into_iter().enumerate() {
        mode(&f, fault);
        let mut rows = valid[..3].to_vec();
        rows.extend(tail);
        events(&f, &rows);
        check_failure(Codex, &f, n, fault, reason);
    }

    assert!(read_log(&f, "publications").is_empty());
    owner.stop(&f);
}

fn check_failure(cli: Cli, f: &Fixture, n: usize, fault: &str, reason: &str) {
    let cmd = cli
        .submit()
        .replace("--out result", &format!("--out trial{n}"));
    let receipt = f.json(&cmd);
    let id = receipt["run_id"].as_str().unwrap();
    let status = f.wait_state(id, "worker_failed");
    assert!(
        status["latest"].as_str().unwrap().contains(reason),
        "{fault}: {status}"
    );
    assert_eq!(status["result"], "unresolved");
    assert_eq!(status["publication"], "unpublished");
    assert_eq!(status["cleanup"], "confirmed");
    assert!(status["completed"].as_array().unwrap().is_empty());
    let action = status["next_action"].as_str().unwrap();
    let next = match fault {
        "quota" => "budget",
        "auth" => "operator configuration",
        "refusal" => "review the assignment",
        _ => "inspect the worker failure",
    };
    assert!(action.contains(next), "{action}");
    let worker = &status["worker"];
    assert!(worker["candidate_sha256"].is_null() && worker["claim"].is_null());
    assert_eq!(worker["attempts"].as_array().unwrap().len(), 1);
    let attempt = &worker["attempts"][0];
    assert!(attempt["elapsed_ms"].is_number());

    if cli == Codex
        && matches!(
            fault,
            "nonzero"
                | "truncated"
                | "unexpected-tool"
                | "rerouted"
                | "missing"
                | "concealed"
                | "reordered"
        )
    {
        assert_eq!(attempt["usage"]["input_tokens"], 400);
    } else if cli == Claude
        && matches!(
            fault,
            "nonzero" | "error-flag" | "switch" | "missing" | "concealed"
        )
    {
        assert_eq!(attempt["usage"]["input_tokens"], 1150);
        assert_eq!(attempt["estimated_cost_usd"], 0.0123);
    } else if matches!(fault, "repeated-terminal" | "bad-counts" | "auth")
        || (cli == Codex && fault == "quota")
    {
        assert!(attempt["usage"].is_null());
    }

    no_leaks(&worker.to_string(), f.root.path());

    for field in ["latest", "next_action"] {
        no_leaks(status[field].as_str().unwrap(), f.root.path());
    }

    let saved = Store::open(&f.root.path().join(format!("trial{n}")), true).unwrap();
    assert_eq!(saved.journal.input_sha256.len(), 4);
    let encoded = serde_json::to_string(&saved.journal.worker_attempts).unwrap();
    no_leaks(&encoded, f.root.path());
    drop(saved);
    assert_eq!(receipt, f.json(&cmd));
    finish(
        &mut f.client(&format!(
            "tho retry --trust-local {id} {}",
            attempt["id"].as_str().unwrap()
        )),
        "unauthorized",
    );
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "UNRESOLVED",
    );
    finish(&mut f.client(&format!("tho candidate {id}")), "no accepted");
    assert_eq!(read_log(f, "workers").len(), n + 1);
    assert_eq!(read_log(f, "receipts"), vec!["stdin"; n + 1]);
    assert_eq!(
        read_log(f, "preflights").len(),
        usize::from(cli == Claude) * (n + 1)
    );
    f.calls(&[]);
    println!(
        "{cli:?} {fault}: {}. 1 launch, 0 candidates, 0 checks. {action}",
        status["latest"]
    );
}

#[test]
fn claude_failures_never_release_a_candidate_or_retry() {
    let f = setup(Claude, false);
    let mut owner = f.serve("");
    let valid = claude_result(ORDERED, true);
    let change = |key: &str, value| {
        let mut attempt = valid.clone();
        attempt[key] = value;
        attempt
    };
    let error =
        |message| json!({"type":"result","subtype":"success","is_error":true,"result":message});
    let cases = [
        ("malformed", vec![json!("not-json")], "malformed"),
        (
            "tool",
            vec![change(
                "usage",
                json!({"server_tool_use":{"web_search_requests":1}}),
            )],
            "unexpected tool use",
        ),
        (
            "permission",
            vec![change(
                "permission_denials",
                json!([{"tool_name":"transcript-marker"}]),
            )],
            "conflicting",
        ),
        (
            "incomplete",
            vec![change("stop_reason", json!("max_tokens"))],
            "conflicting",
        ),
        ("truncated", vec![valid.clone()], "malformed"),
        (
            "repeated-terminal",
            vec![valid.clone(), valid.clone()],
            "malformed",
        ),
        ("nonzero", vec![valid.clone()], "exit 9"),
        ("open-pipe", vec![valid.clone()], "incomplete output"),
        (
            "error-flag",
            vec![change("is_error", json!(true))],
            "failed turn",
        ),
        (
            "missing",
            vec![change("structured_output", Value::Null)],
            "missing structured",
        ),
        (
            "contradictory",
            vec![change("result", json!("a second answer transcript-marker"))],
            "conflicting",
        ),
        (
            "earlier",
            vec![change("earlier_results", json!(["transcript-marker"]))],
            "conflicting",
        ),
        (
            "extra-turn",
            vec![change("num_turns", json!(2))],
            "conflicting",
        ),
        (
            "failed",
            vec![change("subtype", json!("error_max_turns"))],
            "failed turn",
        ),
        (
            "bad-counts",
            vec![change("usage", json!({"input_tokens":11}))],
            "conflicting",
        ),
        (
            "quota",
            vec![error("rate_limit transcript-marker")],
            "quota exhausted",
        ),
        ("auth", vec![], "authentication missing"),
        (
            "refusal",
            vec![change("stop_reason", json!("refusal"))],
            "worker refused",
        ),
        (
            "switch",
            vec![change("modelUsage", json!({"claude-opus-4-6":{}}))],
            "different model",
        ),
        (
            "conflict",
            vec![change("model", json!("claude-opus-4-6"))],
            "conflicting",
        ),
        (
            "conflicting-usage",
            vec![change(
                "modelUsage",
                json!({"claude-haiku-4-5":{}, "claude-opus-4-6":{}}),
            )],
            "malformed",
        ),
        (
            "concealed",
            vec![claude_result(&format!("{ORDERED}// hidden\u{202e}"), true)],
            "hide code from review",
        ),
        (
            "oversize-claim",
            vec![change(
                "structured_output",
                json!({"claim":"x".repeat(4096),"source":ORDERED}),
            )],
            "claim exceeds",
        ),
        ("flood", vec![], "output limit"),
        ("flood-err", vec![], "output limit"),
    ];

    for (n, (fault, rows, reason)) in cases.into_iter().enumerate() {
        mode(&f, fault);
        events(&f, &rows);
        check_failure(Claude, &f, n, fault, reason);
    }

    assert!(read_log(&f, "publications").is_empty());
    owner.stop(&f);
}
