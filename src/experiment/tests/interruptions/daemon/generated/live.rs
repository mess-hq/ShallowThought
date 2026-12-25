//! Keep the CLI double outside the production code. Both the fixture and
//! real Git/Go runs use the normal daemon, process group, handoff and replay.

mod auth;
mod authority;
mod evidence;
mod hold;
mod options;
mod protocol;
mod requirements;
mod selection;

use super::*;
use crate::experiment::store::Managed;
use Cli::{Claude, Codex};
use hold::Hold;

const SUBMIT: &str = "tho run propose --project draft/tho.toml --environment codex.toml --allow-codex --out result --detach --json";
const PLAN: &str = "tho plan propose --project draft/tho.toml --environment codex.toml";
const ORDERED: &str = include_str!("../../../../../../examples/dedup/ordered.go");
const SORTED: &str = include_str!("../../../../../../examples/dedup/sorted.go");
const PROVIDERS: [Cli; 2] = [Codex, Claude];
const MODEL: &str = "claude-sonnet-4-6";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cli {
    Codex,
    Claude,
}

impl Cli {
    fn name(self) -> &'static str {
        match self {
            Codex => "codex",
            Claude => "claude",
        }
    }

    fn model(self) -> &'static str {
        match self {
            Codex => "test-model",
            Claude => MODEL,
        }
    }

    /// One more line for the profile that ends its settings file.
    fn option(self, level: &str) -> String {
        let key = match self {
            Codex => "reasoning_effort",
            Claude => "effort",
        };

        format!("options = {{ {key} = \"{level}\" }}\n")
    }

    fn verb(self) -> &'static str {
        match self {
            Codex => "exec",
            Claude => "-p",
        }
    }

    fn grant(self) -> String {
        format!("--allow-provider {}", self.name())
    }

    fn submit(self) -> String {
        SUBMIT
            .replace("codex.toml", &format!("{}.toml", self.name()))
            .replace("--allow-codex", &self.grant())
    }

    fn generate(self, id: &str) -> String {
        format!(
            "tho resume {} --environment {}.toml {id}",
            self.grant(),
            self.name()
        )
    }

    fn respond(self, f: &Fixture, source: &str, usage: bool) {
        let rows = match self {
            Codex => {
                let mut rows = transcript(source);

                if !usage {
                    rows[4] = json!({"type":"turn.completed","model":self.model()});
                }

                rows
            }
            Claude => vec![claude_result(source, usage)],
        };
        events(f, &rows);
    }
}

fn claude_result(source: &str, usage: bool) -> Value {
    let mut result = json!({
        "type":"result", "subtype":"success", "is_error":false, "num_turns":1,
        "duration_ms":1000, "duration_api_ms":930, "stop_reason":"tool_use",
        "session_id":"thread-marker", "uuid":"transcript-marker", "result":"",
        "structured_output":{"claim":"Preserves first occurrences.", "source":source},
        "permission_denials":[]
    });

    if usage {
        result["total_cost_usd"] = json!(0.0123);
        result["usage"] = json!({"input_tokens":50, "cache_read_input_tokens":1000, "cache_creation_input_tokens":100, "output_tokens":200, "service_tier":"standard", "server_tool_use":{"web_search_requests":0,"web_fetch_requests":0}});
        result["modelUsage"] = json!({MODEL:{"inputTokens":50,"cacheReadInputTokens":1000,"cacheCreationInputTokens":100,"outputTokens":200,"costUSD":0.0123,"contextWindow":200000,"maxOutputTokens":32000}});
    } else {
        result["model"] = json!(MODEL);
    }

    result
}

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

fn setup(cli: Cli, go: bool) -> Fixture {
    let f = if go { git_project() } else { project() };
    let root = f.root.path();
    double(&root.join("fixture-cli"), include_bytes!("provider.sh"));

    let marker = if cfg!(target_os = "macos") {
        "require-user"
    } else {
        "omit-user"
    };
    fs::write(root.join(marker), "").unwrap();
    // Use the same executable selector in each lab. Random temporary
    // paths must not account for a difference between assignment IDs.
    fs::write(
        root.join("codex.toml"),
        r#"version = 1
worker = "codex"
[providers.codex]
executable = "fixture-cli"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.codex]
provider = "codex"
model = "test-model"
"#,
    )
    .unwrap();
    fs::write(
        root.join("claude.toml"),
        r#"version = 1
worker = "claude"
[providers.claude]
executable = "fixture-cli"
cli_version = "2.1.353"
[agents.claude]
provider = "claude"
model = "claude-sonnet-4-6"
"#,
    )
    .unwrap();
    mode(&f, "normal");
    cli.respond(&f, ORDERED, true);
    f
}

fn trust(id: &str, sha: &str) -> String {
    format!("tho resume --trust-local --candidate-sha256 {sha} {id}")
}

fn check_command(cli: Cli, f: &Fixture, go: bool) {
    let root = f.root.path();
    let args = read_log(f, "argv");

    match cli {
        Codex => assert_eq!(
            args,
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
        ),
        Claude => {
            // Neither workspace contains the other, and only one remains.
            let [check, model] =
                ["status-dir", "worker-dir"].map(|name| PathBuf::from(&read_log(f, name)[0]));
            assert!(!check.starts_with(&model) && !model.starts_with(&check));
            assert!(!check.exists() && model.exists());
            assert_eq!(
                read_log(f, "status-argv"),
                [
                    "--restricted",
                    "--safe-mode",
                    "--strict-mcp-config",
                    "--settings",
                    r#"{"disableAllHooks":true,"forceLoginMethod":"claudeai","fallbackModel":[]}"#,
                    "auth",
                    "status",
                    "--json",
                ]
            );
            assert_eq!(
                args,
                [
                    "-p",
                    "--restricted",
                    "--safe-mode",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--disallowedTools",
                    "mcp__*",
                    "--settings",
                    r#"{"disableAllHooks":true,"forceLoginMethod":"claudeai","fallbackModel":[]}"#,
                    "--disable-slash-commands",
                    "--no-chrome",
                    "--permission-mode",
                    "dontAsk",
                    "--permission-prompts",
                    "none",
                    "--no-session-persistence",
                    "--system-prompt-snapshot",
                    "off",
                    "--prompt-suggestions",
                    "false",
                    "--max-turns",
                    "1",
                    "--system-prompt",
                    "Return the requested structured proposal using only the supplied assignment. Do not access files or run commands.",
                    "--model",
                    MODEL,
                    "--output-format",
                    "json",
                    "--json-schema",
                    read_log(f, "schema")[0].as_str()
                ]
            );
        }
    }

    let schema: Value = serde_json::from_slice(&fs::read(root.join("schema")).unwrap()).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["claim", "source"]));
    let prompt = fs::read_to_string(root.join("prompt")).unwrap();
    assert!(prompt.contains("first-occurrence order") && prompt.contains("candidate.go"));

    if go {
        assert!(prompt.contains("Can a set preserve first-occurrence order?"));
        assert!(prompt.ends_with(include_str!("../../../../../../examples/dedup/baseline.go")));
    } else {
        assert_eq!(
            prompt,
            concat!(
                "Propose one Go implementation for this deduplication assignment. ",
                "Return only a JSON object with a short claim and the entire source for candidate.go. ",
                "Do not use tools or write files. Begin the file with package main on its own line. ",
                "Define func dedup(input []int) []int using the standard library only. ",
                "Keep first-occurrence order, leave the input unchanged, preserve nil and non-nil empty slices. ",
                "Do not include main or tests. State a claim, not test results.\n",
                "Question: Does a set preserve order?\nPinned baseline:\noriginal"
            )
        );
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

fn exercise(cli: Cli, go: bool) -> (Value, Value) {
    let f = setup(cli, go);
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
            ("USER", "private-marker"),
            ("ANTHROPIC_API_KEY", "private-marker"),
            ("ANTHROPIC_AUTH_TOKEN", "private-marker"),
            ("ANTHROPIC_BASE_URL", "private-marker"),
            ("CLAUDE_CODE_OAUTH_TOKEN", "private-marker"),
            ("CLAUDE_CONFIG_DIR", "private-marker"),
            ("CODEX_HOME", "private-marker"),
        ],
    );
    mode(&f, "hold");
    let receipt = status_json(f.client(&cli.submit()).env("PATH", &path).output().unwrap());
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
    assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    check_command(cli, &f, go);
    fs::write(root.join("release"), "").unwrap();
    owner.checkpoint("worker-accepted");
    let accepted = f.json(&format!("tho status {id} --json"));
    let sha = bundle::digest(ORDERED.as_bytes());
    assert_eq!(accepted["worker"]["candidate_sha256"], sha);
    assert_eq!(accepted["pause_requested"], true);
    assert!(accepted["approved_candidate_sha256"].is_null());
    assert_eq!(accepted["worker"]["attempts"][0]["id"], attempt);
    let observed = &accepted["worker"]["attempts"][0];
    assert_eq!(accepted["worker"]["runtime"], cli.name());

    match cli {
        Codex => {
            assert_eq!(observed["usage"]["input_tokens"], 400);
            assert_eq!(observed.get("observed_model"), Some(&Value::Null));
        }
        Claude => {
            assert_eq!(observed["usage"]["input_tokens"], 1150);
            assert_eq!(observed["usage"]["uncached_input_tokens"], 50);
            assert_eq!(observed["estimated_cost_usd"], 0.0123);
            assert_eq!(observed["observed_model"], MODEL);
        }
    }

    let prompt = fs::read_to_string(root.join("prompt")).unwrap();
    let schema = fs::read_to_string(root.join("schema")).unwrap();
    let database = Connection::open(f.database()).unwrap();
    let raw: Vec<u8> = database
        .query_row("SELECT journal FROM run WHERE id=1", [], |row| row.get(0))
        .unwrap();
    let journal: Value = serde_json::from_slice(&raw).unwrap();
    no_leaks(&journal["worker_attempts"].to_string(), root);
    no_leaks(&journal["plan"].to_string(), root);
    drop(database);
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
    let mut originals = vec![
        "draft",
        "source",
        "fixture-cli",
        "codex.toml",
        "claude.toml",
        "events",
    ];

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
    let resume = trust(id, &sha);
    finish(
        other_shell(&resume).env("PATH", format!("{path}:{}", away.display())),
        "incompatible execution context",
    );

    if !go {
        let tool = root.join("go");
        let original = fs::read(&tool).unwrap();
        fs::write(&tool, "changed tool").unwrap();
        finish(&mut other_shell(&resume), "incompatible execution context");
        fs::write(&tool, original).unwrap();
    }

    let still_paused = f.json(&format!("tho status {id} --json"));
    assert_eq!(still_paused["state"], "paused");
    assert!(still_paused["approved_candidate_sha256"].is_null());
    f.calls(&[]);
    finish(&mut other_shell(&resume), "");
    let completed = finished(&f, &receipt);
    assert_eq!(completed["worker"], accepted["worker"]);
    assert_eq!(completed["approved_candidate_sha256"], sha);
    assert_eq!(completed["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    let record = f.record();
    assert_eq!(record["version"], if cli == Codex { 4 } else { 5 });
    assert_eq!(record["worker"]["approved_candidate_sha256"], sha);
    assert_eq!(record["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(
        record["worker"]["attempts"][0]["usage"]["output_tokens"],
        200
    );
    let key = if cli == Codex { "codex" } else { "provider" };
    let task = &record["plan"]["effective"]["assignment"];
    assert_eq!(task[key]["model"], cli.model());
    let report = f.file("report.txt");

    if cli == Codex {
        assert!(report.contains("Observed model unknown") && report.contains("400 input"));
    } else {
        assert!(
            report.contains("Observed model claude-sonnet-4-6") && report.contains("1150 input")
        );
        assert!(report.contains("CLI estimate (USD) 0.0123, billed charges unknown"));
    }

    no_leaks(&report, root);
    no_leaks(&record.to_string(), root);
    finish(&mut other_shell(&resume), "");
    redeliver(&f, 0);
    assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    assert_eq!(read_log(&f, "publications"), ["published"]);
    f.calls(&ALL);
    println!(
        "{cli:?} double ordered {id} assignment {} attempt {attempt} deadline {} digest {sha}. Owner killed, writer removed, inspected offline. Generation 1, evaluator 5, publication 1. Wrong or missing digest, duplicate resume and redelivery added zero calls.",
        receipt["plan_id"], receipt["deadline_unix_ms"]
    );

    for name in &originals {
        fs::rename(away.join(name), root.join(name)).unwrap();
    }

    mode(&f, "normal");
    cli.respond(&f, SORTED, false);
    let sorted_cmd = cli.submit().replace("--out result", "--out sorted");
    let second = status_json(f.client(&sorted_cmd).env("PATH", &path).output().unwrap());
    let second_id = second["run_id"].as_str().unwrap();
    let paused = f.wait_state(second_id, "paused");
    let second_sha = bundle::digest(SORTED.as_bytes());
    assert_eq!(paused["worker"]["candidate_sha256"], second_sha);
    assert!(paused["worker"]["attempts"][0]["usage"].is_null());
    assert_eq!(
        paused["worker"]["attempts"][0]["observed_model"],
        cli.model()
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
    assert_eq!(read_log(&f, "workers"), [cli.verb(), cli.verb()]);
    assert_eq!(
        read_log(&f, "preflights").len(),
        if cli == Claude { 2 } else { 0 }
    );
    assert_eq!(read_log(&f, "publications"), ["published", "published"]);
    println!(
        "{cli:?} double sorted {second_id} digest {second_sha}. Generation 1, evaluator 3, timings 0, publication 1. Expected [3,1,2], observed [1,2,3]."
    );
    finish(&mut f.client("tho daemon stop"), "");
    let copies = tempdir().unwrap();
    copy_files(&f.out, &copies.path().join("ordered"));
    copy_files(&sorted, &copies.path().join("sorted"));
    let comparison = json!({
        "selector":task[key]["executable_sha256"], "prompt":prompt, "schema":schema,
        "ordered": [completed["worker"]["claim"], sha, completed["result"]],
        "sorted": [rejected["worker"]["claim"], second_sha, rejected["result"]],
    });
    assert_eq!(receipt["plan_id"], second["plan_id"]);
    let original = root.to_path_buf();
    drop(f);
    assert!(!original.exists());
    replay_pair(copies.path(), go, "ordered", "sorted");
    (receipt["plan_id"].clone(), comparison)
}

fn conformance(go: bool) {
    let (codex, first) = exercise(Codex, go);
    let (claude, second) = exercise(Claude, go);
    assert_ne!(codex, claude);
    assert_eq!(first, second);
    println!(
        "Same assignment inputs, claims, digests and verdicts. Distinct plans {codex} and {claude}."
    );
}

#[test]
fn one_turn_recovers_review_and_replays_after_cleanup() {
    conformance(false);
}

#[test]
#[ignore = "explicit local Git and Go qualification, using executable Codex and Claude doubles"]
fn claude_and_codex_double_go() {
    conformance(true);
}

#[test]
fn a_third_protocol_inherits_generation_consent_review_recovery_and_replay() {
    let f = project();
    let root = f.root.path();
    let bin = root.join("fixture-echo");
    let proposal = json!({"claim":"Preserves first occurrences.","source":ORDERED});
    double(
        &bin,
        format!(
            "#!/bin/sh\nset -eu\nread -r prompt\necho echo >> \"$PATH/workers\"\nprintf '%s\\n' '{proposal}'\n"
        ),
    );
    fs::write(
        root.join("echo.toml"),
        "version=1\nworker='echo'\n[providers.echo]\nexecutable='fixture-echo'\ncli_version='1.0.0'\n[agents.echo]\nprovider='echo'\nmodel='fixture'\n",
    )
    .unwrap();
    let cmd = SUBMIT.replace("codex.toml", "echo.toml");
    let mut owner = f.serve("worker-accepted");
    finish(&mut f.client(&cmd), "matching");
    finish(
        &mut f.client(&cmd.replace("--allow-codex", "")),
        "--allow-provider echo",
    );
    assert!(read_log(&f, "workers").is_empty());
    let receipt = f.json(&cmd.replace("--allow-codex", "--allow-provider echo"));
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("worker-accepted");
    owner.crash();
    fs::remove_file(bin).unwrap();
    let status = f.json(&format!("tho status {id} --json"));
    let sha = bundle::digest(ORDERED.as_bytes());
    assert_eq!(status["state"], "paused");
    assert_eq!(status["worker"]["candidate_sha256"], sha);
    assert_eq!(status["worker"]["runtime"], "echo");
    assert!(status["approved_candidate_sha256"].is_null());
    finish(&mut f.client(&trust(id, &"0".repeat(64))), "matching");
    f.calls(&[]);
    finish(&mut f.client(&trust(id, &sha)), "");
    finished(&f, &receipt);
    assert_eq!(f.record()["version"], 5);
    finish(&mut f.client("tho daemon stop"), "");
    finish(&mut f.client("tho replay --trust-local result"), "");
    f.calls(&[ALL.as_slice(), &ALL[..3]].concat());
    assert_eq!(read_log(&f, "workers"), ["echo"]);
    assert_eq!(read_log(&f, "publications"), ["published"]);
}
