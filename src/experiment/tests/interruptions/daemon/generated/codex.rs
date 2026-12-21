//! Keep the CLI double outside the production code. Both the fixture and
//! real Git/Go runs use the normal daemon, process group, handoff and replay.

use super::*;
use crate::experiment::store::Managed;

const SUBMIT: &str = "tho run propose --project draft/tho.toml --environment codex.toml --allow-codex --out result --detach --json";
const PLAN: &str = "tho plan propose --project draft/tho.toml --environment codex.toml";
const ORDERED: &str = include_str!("../../../../../../examples/dedup/ordered.go");
const SORTED: &str = include_str!("../../../../../../examples/dedup/sorted.go");

fn message(text: &str) -> Value {
    json!({"type":"item.completed","item":{"id":"item_2","type":"agent_message","phase":"final_answer","text":text}})
}

fn proposal(source: &str) -> Value {
    message(&json!({"claim":"Preserves first occurrences.", "source":source}).to_string())
}

fn transcript(source: &str) -> Vec<Value> {
    vec![
        json!({"type":"thread.started","thread_id":"thread-marker"}),
        json!({"type":"turn.started"}),
        json!({"type":"item.completed","item":{"id":"item_1","type":"reasoning","text":"transcript-marker"}}),
        proposal(source),
        json!({"type":"turn.completed","usage":{"input_tokens":400,"cached_input_tokens":100,"cache_write_input_tokens":0,"output_tokens":200,"reasoning_output_tokens":30}}),
    ]
}

fn events(f: &Fixture, rows: &[Value]) {
    let mut bytes = Vec::new();
    for row in rows {
        serde_json::to_writer(&mut bytes, row).unwrap();
        bytes.push(b'\n');
    }
    fs::write(f.root.path().join("events"), bytes).unwrap();
}

fn setup(go: bool) -> Fixture {
    let f = if go { git_project() } else { project() };
    let root = f.root.path();
    let fake = root.join("fixture-cli");
    fs::write(&fake, include_bytes!("codex.sh")).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        root.join("codex.toml"),
        format!(
            r#"version = 1
worker = "codex"
[codex]
executable = '{}'
cli_version = "0.179.0"
model = "test-model"
sandbox = "read-only"
"#,
            fake.display()
        ),
    )
    .unwrap();
    mode(&f, "normal");
    events(&f, &transcript(ORDERED));
    f
}

fn trust(id: &str, sha: &str) -> String {
    format!("tho resume --trust-local --candidate-sha256 {sha} {id}")
}

fn check_command(f: &Fixture, go: bool) {
    let root = f.root.path();
    assert_eq!(
        read_log(f, "argv"),
        [
            "exec",
            "--sandbox",
            "read-only",
            "--ephemeral",
            "--skip-git-repo-check",
            "--ignore-user-config",
            "--ignore-rules",
            "--no-subagents",
            "--disable",
            "multi_agent_v2",
            "--disable",
            "shell_tool",
            "--disable",
            "unified_exec",
            "--disable",
            "shell_snapshot",
            "--disable",
            "view_image",
            "--disable",
            "image_generation",
            "--disable",
            "browser_use_external",
            "--disable",
            "hooks",
            "--disable",
            "plugins",
            "--disable",
            "apps",
            "--disable",
            "memories",
            "--disable",
            "unbounded_connection_retries",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "web_search=\"disabled\"",
            "-c",
            "forced_login_method=\"chatgpt\"",
            "-c",
            "project_doc_max_bytes=0",
            "--model",
            "test-model",
            "--json",
            "--output-schema",
            "response.schema.json",
            "-",
        ]
    );
    let schema: Value = serde_json::from_slice(&fs::read(root.join("schema")).unwrap()).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["claim", "source"]));
    let prompt = fs::read_to_string(root.join("prompt")).unwrap();
    assert!(prompt.contains("first-occurrence order") && prompt.contains("candidate.go"));
    if go {
        assert!(prompt.contains("Can a set preserve first-occurrence order?"));
        assert!(prompt.ends_with(include_str!("../../../../../../examples/dedup/baseline.go")));
    } else {
        assert!(prompt.contains("Does a set preserve order?"));
        assert!(prompt.ends_with("original\n"));
    }
    for forbidden in [
        "contract.json",
        "evaluate.sh",
        "evaluator.go",
        "[3,1,3,2]",
        "assignment_id",
        "attempt_id",
        "fixture-cli",
        "private-marker",
        "local edits",
        "untracked edit",
        "staged edit",
        "sort.Ints",
        "seen := make(",
        root.to_str().unwrap(),
    ] {
        assert!(!prompt.contains(forbidden), "{forbidden:?} in {prompt}");
    }
}

fn no_leaks(text: &str, root: &Path) {
    for secret in [
        "diagnostic-marker",
        "thread-marker",
        "transcript-marker",
        "private-marker",
        "fixture-cli",
        root.to_str().unwrap(),
    ] {
        assert!(!text.contains(secret), "leaked {secret:?}");
    }
}

fn exercise_codex(go: bool) {
    let f = setup(go);
    let root = f.root.path();
    let path = search_path(root, go);
    let away = root.join("elsewhere");
    fs::create_dir(&away).unwrap();
    let other_shell = |args: &str| {
        let mut cmd = f.client(args);
        cmd.current_dir(&away).env("PATH", &path);
        cmd
    };
    let mut owner = f.configured(
        "worker-accepted",
        &[
            ("OPENAI_API_KEY", "private-marker"),
            ("CODEX_API_KEY", "private-marker"),
            ("PRIVATE_MARKER", "private-marker"),
        ],
    );
    mode(&f, "hold");
    let receipt = status_json(f.client(SUBMIT).env("PATH", &path).output().unwrap());
    let id = receipt["run_id"].as_str().unwrap();
    wait_for(&f, "writer.ready");
    let pending = f.json(&format!("tho status {id} --json"));
    let attempt = pending["outstanding"]["id"].as_str().unwrap();
    assert_eq!(pending["step"], "worker");
    assert!(pending["worker"]["candidate_sha256"].is_null());
    finish(
        &mut other_shell(&format!("tho candidate {id}")),
        "no accepted",
    );
    let mut watcher = other_shell(&format!("tho attach {id}"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    observe(watcher.stdout.as_mut().unwrap(), attempt);
    kill(watcher);
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    check_command(&f, go);
    fs::write(root.join("release"), "").unwrap();
    owner.checkpoint("worker-accepted");
    let accepted = f.json(&format!("tho status {id} --json"));
    let sha = bundle::digest(ORDERED.as_bytes());
    assert_eq!(accepted["worker"]["candidate_sha256"], sha);
    assert_eq!(accepted["pause_requested"], true);
    assert!(accepted["approved_candidate_sha256"].is_null());
    assert_eq!(accepted["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(
        accepted["worker"]["attempts"][0]["usage"]["input_tokens"],
        400
    );
    assert!(accepted["worker"]["attempts"][0]["observed_model"].is_null());
    f.calls(&[]);
    assert!(read_log(&f, "publications").is_empty());
    owner.crash();

    let mut writers = 0;
    for entry in fs::read_dir(f.database().parent().unwrap()).unwrap() {
        let dir = entry.unwrap().path();
        if dir.is_dir()
            && dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".tho-")
        {
            if dir.join("candidate.go").exists() {
                assert_eq!(
                    fs::read(dir.join("candidate.go")).unwrap(),
                    ORDERED.as_bytes()
                );
                writers += 1;
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }
    assert_eq!(writers, 1);
    let mut originals = vec!["draft", "source", "fixture-cli", "codex.toml", "events"];
    if go {
        originals.push("checks");
    } else {
        originals.extend(["git", "checkout"]);
    }
    for name in &originals {
        fs::rename(root.join(name), away.join(name)).unwrap();
    }
    let offline = status_json(
        other_shell(&format!("tho status {id} --json"))
            .output()
            .unwrap(),
    );
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["state"], "paused");
    let source = other_shell(&format!("tho candidate {id}"))
        .output()
        .unwrap();
    assert!(source.status.success(), "{source:?}");
    assert_eq!(
        source
            .stdout
            .strip_prefix(b"\nrunning 1 test\n")
            .unwrap_or(&source.stdout),
        ORDERED.as_bytes()
    );
    assert!(!root.join(".codex").exists());
    finish(&mut other_shell(&format!("tho attach {id}")), "");
    for snapshot in [&accepted, &offline, &f.json("tho list --json")[0]] {
        for key in ["run_id", "plan_id", "deadline_unix_ms"] {
            assert_eq!(snapshot[key], receipt[key]);
        }
        assert_eq!(snapshot["worker"], accepted["worker"]);
        assert!(snapshot["completed"].as_array().unwrap().is_empty());
    }
    finish(
        &mut other_shell(&format!("tho resume --trust-local {id}")),
        "--candidate-sha256",
    );
    finish(&mut other_shell(&trust(id, &"0".repeat(64))), "matching");
    finish(
        &mut other_shell(&format!("tho retry --trust-local {id} {attempt}")),
        "unauthorized",
    );
    assert_eq!(
        f.json(&format!("tho status {id} --json"))["state"],
        "paused"
    );
    f.calls(&[]);
    let resume = trust(id, &sha);
    finish(&mut other_shell(&resume), "");
    let completed = finished(&f, &receipt);
    assert_eq!(completed["worker"], accepted["worker"]);
    assert_eq!(completed["approved_candidate_sha256"], sha);
    assert_eq!(completed["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    let record = f.record();
    assert_eq!(record["version"], 4);
    assert_eq!(record["worker"]["approved_candidate_sha256"], sha);
    assert_eq!(record["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(
        record["worker"]["attempts"][0]["usage"]["output_tokens"],
        200
    );
    assert_eq!(
        record["plan"]["effective"]["assignment"]["codex"]["model"],
        "test-model"
    );
    let report = f.file("report.txt");
    assert!(report.contains("Observed model unknown") && report.contains("400 input"));
    no_leaks(&report, root);
    no_leaks(&record.to_string(), root);
    finish(&mut other_shell(&resume), "");
    redeliver(&f, 0);
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    assert_eq!(read_log(&f, "publications"), ["published"]);
    f.calls(&ALL);
    println!(
        "Codex double ordered {id} assignment {} attempt {attempt} deadline {} digest {sha}. Owner killed, writer removed, inspected offline. Generation 1, evaluator 5, publication 1. Wrong or missing digest, duplicate resume and redelivery added zero calls.",
        receipt["plan_id"], receipt["deadline_unix_ms"]
    );

    for name in &originals {
        fs::rename(away.join(name), root.join(name)).unwrap();
    }
    mode(&f, "normal");
    let mut rows = transcript(SORTED);
    rows[4] = json!({"type":"turn.completed","model":"test-model"});
    events(&f, &rows);
    let sorted_cmd = SUBMIT.replace("--out result", "--out sorted");
    let second = status_json(f.client(&sorted_cmd).env("PATH", &path).output().unwrap());
    let second_id = second["run_id"].as_str().unwrap();
    let paused = f.wait_state(second_id, "paused");
    let second_sha = bundle::digest(SORTED.as_bytes());
    assert_eq!(paused["worker"]["candidate_sha256"], second_sha);
    assert!(paused["worker"]["attempts"][0]["usage"].is_null());
    assert_eq!(
        paused["worker"]["attempts"][0]["observed_model"],
        "test-model"
    );
    finish(&mut other_shell(&trust(second_id, &sha)), "matching");
    f.calls(&ALL);
    finish(&mut other_shell(&trust(second_id, &second_sha)), "");
    let rejected = f.wait_state(second_id, "finished");
    assert_eq!(rejected["result"], "rejected");
    assert_eq!(rejected["publication"], "published");
    let sorted = root.join("sorted");
    let report = fs::read_to_string(sorted.join("report.txt")).unwrap();
    for marker in [
        "[3, 1, 3, 2]",
        "[3, 1, 2]",
        "[1, 2, 3]",
        "skipped",
        "Token usage unknown",
    ] {
        assert!(report.contains(marker), "{report}");
    }
    assert!(
        !sorted.join("baseline-time.stdout").exists()
            && !sorted.join("candidate-time.stdout").exists()
    );
    f.calls(&[&ALL[..], &ALL[..3]].concat());
    assert_eq!(read_log(&f, "workers"), ["exec", "exec"]);
    assert_eq!(read_log(&f, "publications"), ["published", "published"]);
    println!(
        "Codex double sorted {second_id} digest {second_sha}. Generation 1, evaluator 3, timings 0, publication 1. Expected [3,1,2], observed [1,2,3]."
    );
    finish(&mut f.client("tho daemon stop"), "");
    let copies = tempdir().unwrap();
    copy_files(&f.out, &copies.path().join("ordered"));
    copy_files(&sorted, &copies.path().join("sorted"));
    let original = root.to_path_buf();
    drop(f);
    assert!(!original.exists());
    replay_pair(copies.path(), go, "ordered", "sorted");
}

#[test]
fn one_turn_recovers_review_and_replays_after_cleanup() {
    exercise_codex(false);
}

#[test]
#[ignore = "explicit local Git and Go qualification, still using an executable Codex double"]
fn codex_double_go() {
    exercise_codex(true);
}

#[test]
fn offline_selection_never_launches_and_binds_the_operator_settings() {
    let f = setup(false);
    let root = f.root.path();
    let file = root.join("codex.toml");
    let selected = fs::read_to_string(&file).unwrap();
    let preview = || {
        let output = f.client(&format!("{PLAN} --json")).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let data = String::from_utf8(output.stdout).unwrap();
        no_leaks(&data, root);
        serde_json::from_str::<Value>(&data[data.find('{').unwrap()..]).unwrap()
    };
    finish(
        &mut f.client("tho validate --project draft/tho.toml --environment codex.toml"),
        "",
    );
    let p = preview();
    let task = &p["effective"]["assignment"];
    assert_eq!(task["runtime"], "codex");
    assert_eq!(task["max_attempts"], 1);
    assert_eq!(task["codex"]["sandbox"], "read-only");
    assert_eq!(task["codex"]["model"], "test-model");
    assert_eq!(task["output"], "candidate.go");
    assert_eq!(p["effective"]["evaluator"], "dedup");
    assert_eq!(p["effective"]["budget_seconds"], 240);
    assert!(
        p["authorization"]["generation"]
            .as_str()
            .unwrap()
            .contains("--allow-codex")
    );
    assert!(
        p["authorization"]["evaluation"]
            .as_str()
            .unwrap()
            .contains("--candidate-sha256")
    );
    let text = String::from_utf8(f.client(PLAN).output().unwrap().stdout).unwrap();
    for field in [
        "codex",
        "test-model",
        "read-only",
        "candidate.go",
        "dedup",
        "240 s",
        "--allow-codex",
        "--candidate-sha256",
    ] {
        assert!(text.contains(field), "{text}");
    }
    finish(
        &mut f.client(&SUBMIT.replace(" --allow-codex", "")),
        "--allow-codex",
    );
    finish(
        &mut f.client(&SUBMIT.replace("codex.toml", "ordered.toml")),
        "Codex environment",
    );
    assert!(read_log(&f, "workers").is_empty());
    fs::remove_file(root.join("fixture-cli")).unwrap();
    assert_eq!(preview(), p);
    fs::write(&file, format!("{selected}\n# normal whitespace\n")).unwrap();
    assert_eq!(preview()["plan_id"], p["plan_id"]);
    for (from, to) in [
        ("test-model", "different-model"),
        ("fixture-cli", "missing-cli"),
        ("0.179.0", "0.180.0"),
    ] {
        fs::write(&file, selected.replace(from, to)).unwrap();
        assert_ne!(preview()["plan_id"], p["plan_id"]);
    }
    for invalid in [
        selected.replace("read-only", "workspace-write"),
        selected.replace("test-model", "--a-flag"),
        selected.replace("0.179.0", "unverified"),
        selected.replace("codex\"", "scripted-ordered\""),
        selected.replace(root.join("fixture-cli").to_str().unwrap(), "./command"),
        selected.replace(root.join("fixture-cli").to_str().unwrap(), "codex exec"),
        format!("{selected}\nargs = ['--cloud']"),
        "version=1\nworker='codex'".into(),
    ] {
        fs::write(&file, invalid).unwrap();
        finish(&mut f.client(PLAN), "codex.toml");
    }
    fs::write(&file, &selected).unwrap();
    let campaign = root.join("draft/propose.toml");
    let original = fs::read_to_string(&campaign).unwrap();
    for field in [
        "worker='codex'",
        "executable='codex'",
        "allow_codex=true",
        "model='other'",
        "sandbox='workspace-write'",
    ] {
        fs::write(&campaign, format!("{field}\n{original}")).unwrap();
        finish(&mut f.client(SUBMIT), "unknown field");
    }
    assert!(!root.join(".tho").exists() && !f.database().exists());
    f.calls(&[]);
}

#[test]
fn failed_turns_never_release_a_candidate_or_retry() {
    let f = setup(false);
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
        let cmd = SUBMIT.replace("--out result", &format!("--out trial{n}"));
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
        if matches!(
            fault,
            "nonzero"
                | "truncated"
                | "unexpected-tool"
                | "rerouted"
                | "missing"
                | "concealed"
                | "reordered"
        ) {
            assert_eq!(attempt["usage"]["input_tokens"], 400);
        } else if matches!(fault, "repeated-terminal" | "bad-counts" | "quota" | "auth") {
            assert!(attempt["usage"].is_null());
        }
        no_leaks(&worker.to_string(), f.root.path());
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
        assert_eq!(read_log(&f, "workers").len(), n + 1);
        f.calls(&[]);
        println!(
            "{fault}: {}. 1 launch, 0 candidates, 0 checks. {action}",
            status["latest"]
        );
    }
    assert!(read_log(&f, "publications").is_empty());
    owner.stop(&f);
}

fn generate(id: &str) -> String {
    format!("tho resume --allow-codex --environment codex.toml {id}")
}

#[test]
fn lost_dispatch_needs_fresh_generation_consent_for_the_same_selection() {
    let f = setup(false);
    let mut owner = f.serve("dispatch");
    let submit = f.client(SUBMIT).stdout(Stdio::piped()).spawn().unwrap();
    owner.checkpoint("dispatch");
    owner.crash();
    let receipt = status_json(submit.wait_with_output().unwrap());
    let id = receipt["run_id"].as_str().unwrap();
    let mut restarted = f.serve("");
    let before = f.wait_state(id, "interrupted");
    assert_eq!(before["worker"]["attempts"], json!([]));
    assert_eq!(f.json(SUBMIT), receipt);
    let mixed = generate(id).replace("--allow-codex", "--trust-local");
    assert_eq!(f.client(&mixed).output().unwrap().status.code(), Some(2));
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "--allow-codex",
    );
    let file = f.root.path().join("codex.toml");
    let selection = fs::read_to_string(&file).unwrap();
    for other in [
        selection.replace("test-model", "different"),
        selection.replace("fixture-cli", "different"),
        selection.replace("[codex]", "max_elapsed_seconds=10\n[codex]"),
    ] {
        fs::write(&file, other).unwrap();
        finish(&mut f.client(&generate(id)), "matching Codex");
    }
    assert!(read_log(&f, "workers").is_empty());
    fs::write(file, selection).unwrap();
    finish(&mut f.client(&generate(id)), "");
    let end = f.wait_state(id, "paused");
    assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(
        end["worker"]["candidate_sha256"],
        bundle::digest(ORDERED.as_bytes())
    );
    assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    finish(&mut f.client(&generate(id)), "unstarted");
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    f.calls(&[]);
    restarted.stop(&f);
}

#[test]
fn losing_a_live_codex_child_blocks_even_after_a_late_reply() {
    let f = setup(false);
    mode(&f, "hold");
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    wait_for(&f, "writer.ready");
    owner.crash();
    let offline = f.wait_state(id, "blocked");
    assert_eq!(offline["cleanup"], "unconfirmed");
    let attempt = offline["outstanding"]["id"].as_str().unwrap();
    assert_eq!(offline["outstanding"]["step"], "worker");
    assert!(offline["worker"]["candidate_sha256"].is_null());
    assert!(offline["worker"]["attempts"][0]["usage"].is_null());
    let mut next = f.serve("");
    assert_eq!(f.json(SUBMIT), receipt);
    finish(&mut f.client(&generate(id)), "cleanup unconfirmed");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "cleanup unconfirmed",
    );
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    fs::write(f.root.path().join("release"), "").unwrap();
    wait_for(&f, "released");
    finish(
        &mut f.client(&format!("tho retry --trust-local {id} {attempt}")),
        "cleanup unconfirmed",
    );
    finish(
        &mut f.client(&SUBMIT.replace("--out result", "--out other")),
        "slot held",
    );
    let end = f.wait_state(id, "blocked");
    for key in ["outstanding", "worker", "deadline_unix_ms", "cleanup"] {
        assert_eq!(end[key], offline[key]);
    }
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    assert!(read_log(&f, "publications").is_empty());
    f.calls(&[]);
    next.stop(&f);
}

#[test]
fn cancel_and_deadline_close_generation_and_review_to_late_results() {
    for cancel in [true, false] {
        for point in ["writing", "worker-handoff", "worker-accepted"] {
            let f = setup(false);
            if !cancel {
                failures::short_budget(&f);
            }
            if point == "writing" {
                mode(&f, "hold");
            }
            let mut owner = f.serve(point);
            let receipt = f.json(SUBMIT);
            let id = receipt["run_id"].as_str().unwrap();
            if point == "writing" {
                wait_for(&f, "writer.ready");
            } else {
                owner.checkpoint(point);
            }
            if cancel {
                finish(&mut f.client(&format!("tho cancel {id}")), "");
            } else {
                failures::await_deadline(&receipt);
            }
            if point != "writing" {
                owner.release();
            }
            let end = f.wait_state(id, if cancel { "cancelled" } else { "expired" });
            let accepted = point == "worker-accepted";
            assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
            assert_eq!(end["cleanup"], "confirmed");
            assert_eq!(end["result"], "unresolved");
            assert!(end["approved_candidate_sha256"].is_null());
            assert_eq!(end["publication"] == "published", accepted);
            assert_eq!(end["worker"]["candidate_sha256"].is_string(), accepted);
            assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
            let sha = bundle::digest(ORDERED.as_bytes());
            finish(&mut f.client(&trust(id, &sha)), "UNRESOLVED");
            assert_eq!(read_log(&f, "workers"), ["exec"]);
            f.calls(&[]);
            owner.stop(&f);

            // A complete, correctly addressed answer arrives after settlement.
            // Even its original owner can no longer accept another byte.
            let before = fs::read(f.database()).unwrap();
            let mut saved = Store::open(&f.out, false).unwrap();
            let attempt = saved.journal.worker_attempts[0].clone();
            let (capture, answer) = failures::late_success(&receipt, &attempt.id);
            let error = saved
                .complete_worker(
                    &attempt.owner,
                    &attempt.id,
                    Duration::from_millis(1),
                    &capture,
                    &worker::codex::Observation::default(),
                    Ok(answer),
                )
                .unwrap_err();
            assert!(error.to_string().contains("stale or duplicate"));
            drop(saved);
            assert_eq!(fs::read(f.database()).unwrap(), before);
            if accepted {
                assert!(f.record()["worker"]["approved_candidate_sha256"].is_null());
                let err = refuse_before_execution(&f.out);
                assert!(err.contains("UNRESOLVED"), "{err}");
            }
            println!(
                "{point} -> {}. One generation, cleanup confirmed, zero evaluator calls, late delivery refused.",
                end["state"]
            );
        }
    }
}

#[test]
fn damaged_source_cannot_be_reviewed_or_approved() {
    let f = setup(false);
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    f.wait_state(id, "paused");
    owner.stop(&f);
    Connection::open(f.database())
        .unwrap()
        .execute(
            "UPDATE inputs SET data=? WHERE name='candidate'",
            [SORTED.as_bytes()],
        )
        .unwrap();
    let sha = bundle::digest(ORDERED.as_bytes());
    finish(
        &mut f.client(&format!("tho candidate {id}")),
        "candidate checksum mismatch",
    );
    let mut next = f.serve("");
    finish(
        &mut f.client(&trust(id, &sha)),
        "candidate checksum mismatch",
    );
    finish(
        &mut f.client(&trust(id, &bundle::digest(SORTED.as_bytes()))),
        "candidate checksum mismatch",
    );
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    f.calls(&[]);
    next.stop(&f);
}

// Rewrite the committed journal with a valid checksum, as a buggy owner or
// a later code path that skipped the control checks could have saved it.
fn rewrite_journal(f: &Fixture, edit: impl FnOnce(&mut Value)) {
    let db = Connection::open(f.database()).unwrap();
    let bytes: Vec<u8> = db
        .query_row("SELECT journal FROM run WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let mut journal: Value = serde_json::from_slice(&bytes).unwrap();
    edit(&mut journal);
    let bytes = serde_json::to_vec(&journal).unwrap();
    let checksum = bundle::digest(&bytes);
    db.execute(
        "UPDATE run SET journal=?, sha256=? WHERE id=1",
        (bytes, checksum),
    )
    .unwrap();
}

// The owner refuses an unapproved resume first, so these checks never run
// in the lifecycle tests. They must hold on their own.
#[test]
fn the_store_admits_codex_execution_only_for_the_approved_digest() {
    let f = setup(false);
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    f.wait_state(id, "paused");
    owner.stop(&f);
    let sha = bundle::digest(ORDERED.as_bytes());
    let other = bundle::digest(SORTED.as_bytes());

    // A writable owner that bypassed the control checks still records nothing.
    let before = fs::read(f.database()).unwrap();
    let mut store = Store::open(&f.out, false).unwrap();
    for approval in [None, Some(other.clone())] {
        store.journal.managed = Some(Managed::Open);
        store.journal.approved_candidate_sha256 = approval;
        let error = store.begin(Step::Version).unwrap_err().to_string();
        assert!(error.contains("has not been authorized"), "{error}");
    }
    drop(store);
    assert_eq!(fs::read(f.database()).unwrap(), before);

    // A committed journal cannot claim a grant the owner never made.
    for (managed, approval, reason) in [
        ("open", Value::Null, "missing candidate approval"),
        (
            "paused",
            json!(other),
            "approval disagrees with frozen input",
        ),
    ] {
        rewrite_journal(&f, |j| {
            j["managed"] = json!(managed);
            j["approved_candidate_sha256"] = approval;
        });
        let error = Store::open(&f.out, true).err().unwrap().to_string();
        assert!(error.contains(reason), "{managed}: {error}");
        finish(&mut f.client(&format!("tho candidate {id}")), reason);
    }

    // Control: the matching digest loads and admits the first step.
    rewrite_journal(&f, |j| {
        j["managed"] = json!("open");
        j["approved_candidate_sha256"] = json!(sha);
    });
    let mut store = Store::open(&f.out, false).unwrap();
    assert_eq!(store.journal.approved_candidate_sha256, Some(sha));
    store.begin(Step::Version).unwrap();
    assert_eq!(read_log(&f, "workers"), ["exec"]);
    f.calls(&[]);
}

#[test]
fn replay_rejects_inconsistent_approval_and_provider_evidence() {
    let f = setup(false);
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    f.wait_state(id, "paused");
    finish(
        &mut f.client(&trust(id, &bundle::digest(ORDERED.as_bytes()))),
        "",
    );
    finished(&f, &receipt);
    owner.stop(&f);
    let record = f.record();
    for (path, value) in [
        ("/version", json!(3)),
        ("/worker/approved_candidate_sha256", Value::Null),
        (
            "/worker/approved_candidate_sha256",
            json!(bundle::digest(SORTED.as_bytes())),
        ),
        ("/worker/attempts/0/observed_model", json!("switched")),
        ("/worker/attempts/0/usage/cached_input_tokens", json!(500)),
        (
            "/worker/attempts/0/completion/stderr",
            json!("transcript-marker"),
        ),
        ("/worker/attempts/0/completion/status", json!({"exit":9})),
        ("/worker/attempts/0/completion/elapsed_ms", json!(900000)),
        ("/plan/effective/assignment/codex/model", json!("other")),
        (
            "/plan/effective/assignment/codex/sandbox",
            json!("workspace-write"),
        ),
        ("/plan/effective/assignment/max_attempts", json!(2)),
    ] {
        let mut changed = record.clone();
        if path.ends_with("/observed_model") {
            changed["worker"]["attempts"][0]["observed_model"] = value;
        } else {
            *changed.pointer_mut(path).unwrap() = value;
        }
        f.replace_record(&changed);
        let error = refuse_before_execution(&f.out);
        assert!(
            !error.contains("report.txt"),
            "{path} should fail before report verification: {error}"
        );
    }
    f.calls(&ALL);
    assert_eq!(read_log(&f, "workers"), ["exec"]);
}

#[test]
fn missing_selected_executable_never_falls_back_to_path() {
    let f = setup(false);
    let root = f.root.path();
    fs::rename(root.join("fixture-cli"), root.join("codex")).unwrap();
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "worker_failed");
    assert_eq!(view["latest"], "worker could not start");
    assert!(view["worker"]["candidate_sha256"].is_null());
    assert_eq!(view["worker"]["attempts"].as_array().unwrap().len(), 1);
    no_leaks(&view["worker"].to_string(), root);
    assert_eq!(f.json(SUBMIT), receipt);
    assert!(read_log(&f, "workers").is_empty());
    f.calls(&[]);
    owner.stop(&f);
}
