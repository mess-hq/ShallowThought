//! End-to-end tests of the `tho` binary.

#[path = "cli/environment.rs"]
mod environment;
#[path = "cli/investigation.rs"]
mod investigation;
#[path = "cli/questions.rs"]
mod questions;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn bin(args: &[&str]) -> Output {
    // Never read the private home of whoever runs the tests.
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_tho"))
        .args(args)
        .env("HOME", home.path())
        .env_remove("THO_HOME")
        .output()
        .expect("binary runs")
}

fn offline(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tho"))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "")
        .output()
        .unwrap()
}

fn inspect(dir: &Path, args: &[&str]) -> String {
    let output = offline(dir, args);
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn history_help_distinguishes_reading_from_execution() {
    let tmp = tempfile::tempdir().unwrap();
    let help = inspect(tmp.path(), &["history", "--help"]);
    assert!(help.contains("Reading never grants calls or authorizes execution"));
    assert!(help.contains("DRAFT_ID") && help.contains("PROPOSAL_ID"));
    assert!(tmp.path().read_dir().unwrap().next().is_none());
}

#[test]
fn accounting_requires_an_exact_planning_id_and_a_separate_human_acknowledgment() {
    let tmp = tempfile::tempdir().unwrap();
    let help = inspect(tmp.path(), &["account", "--help"]);
    let flag = "--acknowledge-uncertainty";

    for phrase in [
        flag,
        "tho history DRAFT_ID",
        "every outstanding process",
        "disclosure",
        "billing",
        "cannot stop a process",
    ] {
        assert!(help.contains(phrase), "{help}");
    }

    let key = "0123456789abcdef".repeat(2);
    let id = format!("proposal-{key}");

    for args in [
        vec!["account"],
        vec!["account", flag],
        vec!["account", &id],
        vec!["account", &id, "--acknowledge-uncertainty=false"],
        vec!["account", &id, flag, flag],
        vec!["account", &id, flag, &id],
        vec!["account", "latest", flag],
        vec!["account", &format!("draft-{key}"), flag],
        vec!["account", &format!("run-{key}"), flag],
        vec!["account", &format!("qualification-{key}"), flag],
        vec!["account", &format!("experiment-{key}"), flag],
        vec!["account", &format!("review-{}", key.to_uppercase()), flag],
        vec!["account", &format!("round-{key}0"), flag],
        vec!["account", &format!("prepare-{}", &key[1..]), flag],
        vec!["account", &format!("proposal-{}g", &key[1..]), flag],
    ] {
        let result = offline(tmp.path(), &args);
        assert_eq!(result.status.code(), Some(2), "{args:?} {result:?}");
        assert!(result.stdout.is_empty() && !result.stderr.is_empty());
        assert!(tmp.path().read_dir().unwrap().next().is_none());
    }
}

#[test]
fn terminal_hints_cannot_decorate_pipes_or_start_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    for args in [
        &[][..],
        &["Why is this slower?"],
        &["--review"],
        &["versoin"],
        &["--help"],
        &["version"],
        &["list", "--json"],
    ] {
        let expected = offline(root, args);

        for ui in ["", "plain", "rich"] {
            let actual = Command::new(env!("CARGO_BIN_EXE_tho"))
                .args(args)
                .current_dir(root)
                .env_clear()
                .env("HOME", root)
                .env("PATH", "")
                .env("TERM", "xterm-kitty")
                .env("KITTY_WINDOW_ID", "7")
                .env("THO_UI", ui)
                .output()
                .unwrap();
            assert_eq!(actual.status, expected.status);
            assert_eq!(actual.stdout, expected.stdout);
            assert_eq!(actual.stderr, expected.stderr);
        }
    }

    assert!(root.read_dir().unwrap().next().is_none());
}

#[test]
fn a_pipe_cannot_enter_the_guard_or_approve_a_boundary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    for args in [
        &["boundary", "guard"][..],
        &["boundary", "owner"],
        &["boundary", "replay", &"0".repeat(64), "absent.json"],
    ] {
        let result = offline(root, args);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty() && !result.stderr.is_empty());
    }

    assert!(root.read_dir().unwrap().next().is_none());
}

#[test]
fn retired_forms_offer_migration_without_creating_state() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let help = inspect(root, &["--help"]);
    assert!(help.contains("history"));
    assert!(!help.contains("--review") && !help.contains("setup"));

    for args in [
        vec!["--review", "-h"],
        vec!["--review", "--help"],
        vec!["--review", "draft-00000000000000000000000000000000"],
        vec!["Why is this slower?"],
        vec!["Why \x1b[2J this?"],
        vec!["--review"],
        vec!["--review", "Why is this slower?"],
        vec!["--review", "proposal-00000000000000000000000000000000"],
        vec!["--review", "approve", "v1"],
        vec!["--review", "--qualify"],
        vec!["qualify", "proposal-00000000000000000000000000000000"],
        vec!["setup"],
        vec!["setup", "--help"],
    ] {
        let result = offline(root, &args);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty());
        let diagnostic = String::from_utf8(result.stderr).unwrap();
        assert!(
            diagnostic.contains("desktop") && diagnostic.contains("tho history"),
            "{diagnostic}"
        );
        assert!(!diagnostic.contains('\x1b'));
    }

    assert!(root.read_dir().unwrap().next().is_none());
}

#[test]
fn a_proposal_id_cannot_authorize_an_executable_plan() {
    let tmp = investigation::project();
    let root = tmp.path();
    let plan = ["plan", "quoting", "--json"];
    let before = inspect(root, &plan);
    let proposal = format!("proposal-{}", "a".repeat(32));
    let denied = offline(
        root,
        &[
            "run",
            "quoting",
            "--approve-plan",
            &proposal,
            "--out",
            "result",
            "--detach",
        ],
    );
    assert_eq!(denied.status.code(), Some(2), "{denied:?}");
    assert!(String::from_utf8_lossy(&denied.stderr).contains("--approve-plan"));
    assert!(!root.join("result").exists());
    assert!(!root.join("unexpected").exists());
    assert!(!root.join(".tho").exists());
    assert_eq!(before, inspect(root, &plan));
}

#[test]
fn the_offline_design_receipt_cannot_authorize_a_campaign() {
    let tmp = investigation::project();
    let root = tmp.path();
    let receipt: serde_json::Value =
        serde_json::from_str(include_str!("../examples/planning/review-92/approval.json")).unwrap();
    let decision = &receipt["entry"]["decision"];

    for field in ["id", "plan_sha256"] {
        let id = decision[field].as_str().unwrap();
        let denied = offline(
            root,
            &[
                "run",
                "quoting",
                "--approve-plan",
                id,
                "--out",
                "result",
                "--detach",
            ],
        );
        assert_eq!(denied.status.code(), Some(2), "{denied:?}");
        assert!(String::from_utf8_lossy(&denied.stderr).contains("--approve-plan"));
    }

    assert!(!root.join("result").exists());
    assert!(!root.join("unexpected").exists());
    assert!(!root.join(".tho").exists());
}

#[test]
fn verify_rejects_conflicts_before_looking_for_a_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let help = inspect(tmp.path(), &["verify", "--help"]);

    for flag in ["--details", "--verbose", "--json"] {
        assert!(help.contains(flag));
    }

    for (left, right) in [
        ("--details", "--verbose"),
        ("--details", "--json"),
        ("--verbose", "--json"),
    ] {
        let result = offline(tmp.path(), &["verify", left, "missing", right]);
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(message.contains(left) && message.contains(right));
    }

    assert!(tmp.path().read_dir().unwrap().next().is_none());
}

#[test]
fn nested_and_explicit_previews_are_offline_stable_and_preserve_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    for action in ["init", "validate", "plan"] {
        assert!(inspect(root, &[action, "--help"]).contains("Usage: tho"));
    }

    assert!(root.read_dir().unwrap().next().is_none());
    inspect(root, &["init"]);
    let nested = root.join("source/nested");
    fs::create_dir(&nested).unwrap();
    // Neither command may resolve tools, touch private state, or run a launcher.
    fs::write(root.join("source/evaluate.sh"), "exit 99").unwrap();
    fs::write(
        root.join("operator.toml"),
        "version = 1\nmax_elapsed_seconds = 1\n",
    )
    .unwrap();
    inspect(&nested, &["validate"]);
    let args = ["plan", "ordered", "--json"];
    let first = inspect(&nested, &args);
    assert_eq!(first, inspect(&nested, &args));
    assert_eq!(
        first,
        inspect(
            &nested,
            &["plan", "ordered", "--project", "../../tho.toml", "--json"]
        )
    );
    let plan: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(plan["effective"]["max_elapsed_seconds"], 300);
    assert_eq!(plan["effective"]["budget_seconds"], 240);
    assert_eq!(plan["effective"]["output_bytes_per_stream"], 65536);
    assert_eq!(plan["input_sha256"].as_object().unwrap().len(), 6);
    assert_eq!(plan["cases"].as_array().unwrap().len(), 6);
    assert_eq!(plan["workload"]["iterations"], 16);
    assert!(
        plan["runtime"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v.is_null())
    );
    assert!(plan["sources"]["environment_sha256"].is_null());
    let denied = offline(
        &nested,
        &["validate", "--environment", "../../operator.toml"],
    );
    assert_eq!(denied.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&denied.stderr).contains("budget_seconds"));
    fs::write(nested.join("tho.toml"), "version = 9").unwrap();
    assert_eq!(offline(&nested, &args).status.code(), Some(1));
    assert_eq!(
        first,
        inspect(
            &nested,
            &["plan", "ordered", "--project", "../../tho.toml", "--json"]
        )
    );
    let file = root.join("ordered.toml");
    let edited = format!(
        "# private comment\n{}",
        fs::read_to_string(&file).unwrap().replace(" = ", "=")
    );
    fs::write(&file, &edited).unwrap();
    assert!(inspect(root, &["init"]).contains("Created 0"));
    assert_eq!(fs::read_to_string(&file).unwrap(), edited);
    assert_eq!(
        fs::read_to_string(root.join("source/evaluate.sh")).unwrap(),
        "exit 99"
    );
    let changed = inspect(root, &args);
    assert!(!changed.contains("private comment"));
    let formatted: serde_json::Value = serde_json::from_str(&changed).unwrap();
    assert_eq!(formatted["plan_id"], plan["plan_id"]);
    assert_ne!(
        formatted["sources"]["campaign_sha256"],
        plan["sources"]["campaign_sha256"]
    );
    assert!(!root.join(".tho").exists() && !nested.join(".tho").exists());
}

#[test]
fn references_follow_their_owners_and_default_budgets_follow_the_operator() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    inspect(root, &["init"]);
    let author = root.join("research");
    fs::create_dir_all(author.join("checks")).unwrap();
    fs::create_dir(author.join("claims")).unwrap();
    let project = r#"version = 1
name = "research"
source = "../source"
[campaigns]
proposal = "claims/claim.toml"
[evaluators]
shared = "checks/spec.toml"
"#;
    fs::write(author.join("project.toml"), project).unwrap();
    fs::write(
        author.join("checks/spec.toml"),
        "version = 1\ncontract = '../../source/contract.json'",
    )
    .unwrap();
    fs::write(
        author.join("claims/claim.toml"),
        "version = 1\nclaim = 'test'\ncandidate = 'ordered.go'\nevaluator = 'shared'",
    )
    .unwrap();
    let args = [
        "plan",
        "proposal",
        "--project",
        "research/project.toml",
        "--json",
    ];
    let default: serde_json::Value = serde_json::from_str(&inspect(root, &args)).unwrap();
    assert_eq!(default["effective"]["budget_seconds"], 300);
    let chosen = [&args[..], &["--environment", "operator.toml"]].concat();
    let selected: serde_json::Value = serde_json::from_str(&inspect(root, &chosen)).unwrap();
    assert_eq!(selected["effective"]["budget_seconds"], 270);
    assert_ne!(default["plan_id"], selected["plan_id"]);
    assert_eq!(default["input_sha256"], selected["input_sha256"]);
    fs::write(root.join("operator.toml"), "version = 1").unwrap();
    let empty: serde_json::Value = serde_json::from_str(&inspect(root, &chosen)).unwrap();
    assert_eq!(empty["plan_id"], default["plan_id"]);
    assert_ne!(empty["sources"], default["sources"]);
    fs::write(
        author.join("project.toml"),
        format!("{project}unused = 'missing.toml'\n"),
    )
    .unwrap();
    let out = offline(root, &["validate", "--project", "research/project.toml"]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("evaluators.unused") && err.contains("missing.toml"),
        "{err}"
    );
}

#[test]
fn invalid_definitions_never_reach_managed_startup_or_create_a_run() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    inspect(root, &["init"]);
    for (file, old, new, field) in [
        ("tho.toml", "version = 1", "version = 2", "version"),
        (
            "tho.toml",
            "version = 1",
            "version = 1\nenvironment = 'other'",
            "environment",
        ),
        ("tho.toml", "sorted =", "ordered =", "ordered"),
        ("tho.toml", "ordered =", "Ordered =", "Ordered"),
        (
            "tho.toml",
            "source = \"source\"",
            "source = \"unknown\"",
            "source",
        ),
        ("ordered.toml", "version = 1", "version = 2", "version"),
        (
            "ordered.toml",
            "version = 1",
            "version = 1\ncommand = 'other'",
            "command",
        ),
        ("ordered.toml", "ordered.go", "../ordered.go", "candidate"),
        ("ordered.toml", "ordered.go", "missing.go", "candidate"),
        ("ordered.toml", "dedup", "unknown", "evaluator"),
        ("ordered.toml", "240", "0", "budget_seconds"),
        ("ordered.toml", "240", "271", "budget_seconds"),
        ("dedup.toml", "version = 1", "version = 3", "version"),
        (
            "dedup.toml",
            "version = 1",
            "version = 1\ncases = []",
            "cases",
        ),
        ("dedup.toml", "contract.json", "missing.json", "contract"),
        ("operator.toml", "version = 1", "version = 2", "version"),
        ("operator.toml", "270", "301", "max_elapsed_seconds"),
        ("operator.toml", "270", "0", "max_elapsed_seconds"),
        ("operator.toml", "270", "270\nsecret = 'other'", "secret"),
    ] {
        let path = root.join(file);
        let before = fs::read_to_string(&path).unwrap();
        let updated = before.replace(old, new);
        assert_ne!(before, updated);
        fs::write(&path, updated).unwrap();

        for args in [
            &["validate", "--environment", "operator.toml"][..],
            &["plan", "ordered", "--environment", "operator.toml"],
            &[
                "run",
                "ordered",
                "--environment",
                "operator.toml",
                "--out",
                "result",
                "--detach",
            ],
            &[
                "run",
                "ordered",
                "--environment",
                "operator.toml",
                "--out",
                "result",
                "--foreground",
            ],
        ] {
            let out = offline(root, args);
            let message = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(1), "{args:?} {message}");
            assert!(out.stdout.is_empty());
            assert!(
                message.contains(file) && message.contains(field),
                "{args:?}: {message}"
            );
            for absent in [".tho", ".result.tho", "result"] {
                assert!(!root.join(absent).exists());
            }
        }

        fs::write(path, before).unwrap();
    }
}

#[test]
fn an_extensionless_file_is_never_guessed_against_a_project() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    inspect(root, &["init"]);
    fs::write(
        root.join("ordered"),
        r#"{"candidate":"sorted.go","claim":"literal"}"#,
    )
    .unwrap();
    let project = fs::read_to_string(root.join("tho.toml")).unwrap();
    let incomplete = project.replace("source = \"source\"\n", "");
    assert_ne!(project, incomplete);
    for (text, code, expected) in [
        // The project registers the name, so both readings would run.
        (&project, 2, "ambiguous submission ordered"),
        // A project that cannot be read cannot rule out the campaign.
        (&incomplete, 1, "missing field `source`"),
    ] {
        fs::write(root.join("tho.toml"), text).unwrap();
        let out = offline(root, &["run", "ordered", "--out", "result", "--foreground"]);
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(code), "{err}");
        assert!(out.stdout.is_empty());

        for message in [expected, "./ordered", "--project"] {
            assert!(err.contains(message), "{err}");
        }

        for absent in [".tho", ".result.tho", "result"] {
            assert!(!root.join(absent).exists());
        }
    }
}

#[test]
fn question_suffix_is_reserved_before_campaign_discovery_or_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    inspect(root, &["init"]);
    let id = "proposal-00000000000000000000000000000000";
    let grant = ["--request", id, "--grant-planning", "--detach"];
    fs::write(
        root.join("ordered"),
        "version=2\nkind='question'\nquestion='Why?'",
    )
    .unwrap();
    assert!(inspect(root, &["plan", "ordered", "--json"]).contains("ordered"));

    fs::write(root.join("ordered.toml"), "wrong = 'PRIVATE_MARKER'").unwrap();
    let bad = offline(root, &["plan", "ordered.toml", "--json"]);
    assert_eq!(bad.status.code(), Some(1));
    let diagnostic = String::from_utf8(bad.stderr).unwrap();
    assert!(bad.stdout.is_empty() && diagnostic.contains("question TOML"));
    assert!(!diagnostic.contains("PRIVATE_MARKER"));
    let explicit = offline(root, &["run", "./ordered", "--out", "result"]);
    assert_eq!(explicit.status.code(), Some(1));
    assert!(explicit.stdout.is_empty() && !explicit.stderr.is_empty());

    for args in [
        vec!["run", "ordered"],
        vec!["run", "ordered.toml", "--out", "result"],
        vec!["run", "ordered.toml", "--request", id, "--detach"],
        vec!["run", "ordered.toml", "--grant-planning", "--detach"],
        vec!["run", "ordered.toml", "--request", id, "--grant-planning"],
        vec![
            "run",
            "ordered.toml",
            "--request",
            "bad",
            "--grant-planning",
            "--detach",
        ],
        vec!["plan", "ordered.toml", "--project", "tho.toml"],
        vec!["plan", "ordered.toml", "--environment", "env.toml"],
        vec!["experiment", id, "--detach"],
        vec!["experiment", id, "--grant-experiment", "bad"],
        vec!["experiment", id, "--grant-planning"],
        vec!["status", id, "--grant-planning"],
    ] {
        usage_without_output(root, &args);
    }

    for other in ["ordered", "./ordered", "ordered.json"] {
        usage_without_output(root, &[&["run", other][..], &grant].concat());
    }

    for option in [
        &["--out", "result"][..],
        &["--project", "tho.toml"],
        &["--environment", "env.toml"],
        &["--allow-codex"],
        &["--allow-provider", "codex"],
        &["--approve-plan", &"a".repeat(64)],
        &["--foreground"],
    ] {
        usage_without_output(
            root,
            &[&["run", "./ordered.toml"][..], &grant, option].concat(),
        );
    }

    for absent in [".tho", ".result.tho", "result"] {
        assert!(!root.join(absent).exists());
    }
}

fn usage_without_output(root: &Path, args: &[&str]) {
    let output = offline(root, args);
    assert_eq!(output.status.code(), Some(2), "{args:?} {output:?}");
    assert!(output.stdout.is_empty() && !output.stderr.is_empty());
}

#[test]
fn definition_errors_name_only_the_lines_they_concern() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    inspect(root, &["init"]);
    let project = fs::read_to_string(root.join("tho.toml")).unwrap();
    let field = "source = \"source\"\n";
    for (text, expected, unexpected) in [
        // A missing field concerns the whole table, not its first key.
        (
            project.replace(field, ""),
            "fix the v1 TOML definition: missing field `source`",
            " at line ",
        ),
        // A duplicate key keeps its line and name.
        (
            project.replace(field, &format!("{field}name = \"other\"\n")),
            "fix the v1 TOML definition at line 4 (name): duplicate key",
            "other",
        ),
        // A mismatched value can be private, whatever it contains. Temporary
        // paths appear in the message, and on macOS they include "private".
        (
            project.replace("version = 1", "version = \"a-secret, expected a-secret\""),
            "fix the v1 TOML definition at line 1 (version): expected u32",
            "a-secret",
        ),
    ] {
        assert_ne!(text, project);
        fs::write(root.join("tho.toml"), text).unwrap();
        let out = offline(root, &["validate"]);
        let err = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(1), "{err}");
        assert!(err.contains(expected) && !err.contains(unexpected), "{err}");
    }
}

#[test]
fn version_reports_package_version() {
    let out = bin(&["version"]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let expected = format!("tho {}", env!("CARGO_PKG_VERSION"));
    assert!(stdout.starts_with(&expected), "{stdout}");
    assert!(out.stderr.is_empty());
}

#[test]
fn help_succeeds() {
    let out = bin(&["--help"]);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Usage: tho "), "{stdout}");
    assert!(out.stderr.is_empty());
}

#[test]
fn unknown_flag_exits_with_usage_error() {
    let out = bin(&["--no-such-flag"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("--no-such-flag"), "{stderr}");
    assert!(stderr.contains("Usage: tho "), "{stderr}");
}

#[test]
fn no_arguments_without_terminals_prints_usage_to_stderr() {
    let out = bin(&[]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("Usage: tho "), "{stderr}");
}

#[test]
fn experiment_help_and_usage_follow_existing_stream_contracts() {
    for command in [
        "run", "status", "resume", "replay", "daemon", "attach", "pause", "cancel",
    ] {
        let help = bin(&[command, "--help"]);
        assert!(help.status.success(), "{help:?}");
        assert!(help.stderr.is_empty());
        assert!(
            String::from_utf8(help.stdout)
                .unwrap()
                .contains(&format!("Usage: tho {command}"))
        );
        let usage = bin(&[command]);
        assert_eq!(usage.status.code(), Some(2));
        assert!(usage.stdout.is_empty());
        assert!(!usage.stderr.is_empty());
    }
}

#[test]
fn replay_requires_consent_and_refuses_incomplete_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let denied = bin(&["replay", path]);
    assert_eq!(denied.status.code(), Some(2));
    assert!(denied.stdout.is_empty());
    assert!(
        String::from_utf8(denied.stderr)
            .unwrap()
            .contains("--trust-local")
    );

    let incomplete = bin(&["replay", "--trust-local", path]);
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(incomplete.stdout.is_empty());
    assert!(
        String::from_utf8(incomplete.stderr)
            .unwrap()
            .contains("record.sha256")
    );
}

#[test]
fn run_preserves_existing_results_before_starting_a_tool() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap();
    let output = bin(&["run", "examples/dedup/ordered.json", "--out", path]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("new output directory")
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn ambiguous_path_is_rejected_before_starting_a_run() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("result");
    let empty = dir.path().canonicalize().unwrap();
    let empty = empty.to_str().unwrap();
    for path in [
        format!("relative:{empty}"),
        format!("{empty}:."),
        format!(":{empty}"),
        format!("{empty}::{empty}"),
        format!("{empty}:"),
        String::new(),
        format!("{empty}%func"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_tho"))
            .args(["run", "examples/dedup/ordered.json", "--out"])
            .arg(&out)
            .env("PATH", path)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("PATH must contain only absolute"),
            "{result:?}"
        );
        // Even the run directory must precede any possible launch.
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn inspection_is_read_only_and_resumption_requires_consent() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("result");
    let path = out.to_str().unwrap();
    let status = bin(&["status", path, "--json"]);
    assert_eq!(status.status.code(), Some(1));
    assert!(status.stdout.is_empty());
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);

    let denied = bin(&["resume", path]);
    assert_eq!(denied.status.code(), Some(2));
    assert!(denied.stdout.is_empty());
    assert!(
        String::from_utf8(denied.stderr)
            .unwrap()
            .contains("--trust-local")
    );

    // Close admission before spawning any tool. The portable v1 result and
    // the recovery journal must agree across the library and binary.
    let cancelled = std::sync::atomic::AtomicBool::new(true);
    shallowthought::experiment::run(
        std::path::Path::new("examples/dedup/ordered.json"),
        &out,
        "test",
        &cancelled,
    )
    .unwrap_err();
    let db = dir.path().join(".result.tho/run.sqlite3");
    let before = std::fs::read(&db).unwrap();
    let status = bin(&["status", path, "--json"]);
    assert!(status.status.success(), "{status:?}");
    assert!(status.stderr.is_empty());
    let snapshot: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(snapshot["result"], "unresolved");
    assert_eq!(snapshot["publication"], "published");
    assert_eq!(snapshot["closed"], "cancelled");
    assert_eq!(snapshot["completed"].as_array().unwrap().len(), 0);
    let repeat = bin(&["resume", "--trust-local", path]);
    assert_eq!(repeat.status.code(), Some(1));
    assert!(
        String::from_utf8(repeat.stderr)
            .unwrap()
            .contains("cancelled")
    );
    assert!(fs::read(&db).unwrap() == before, "run database changed");

    let saved = dir.path().join("saved");
    fs::rename(&db, &saved).unwrap();
    let missing = bin(&["status", path, "--json"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert!(!db.try_exists().unwrap());

    std::os::unix::fs::symlink(&saved, &db).unwrap();
    let linked = bin(&["status", path, "--json"]);
    assert_eq!(linked.status.code(), Some(1));
    assert!(linked.stdout.is_empty());
    assert!(linked.stderr == b"tho: invalid run database\n");
    assert!(db.symlink_metadata().unwrap().is_symlink());
    assert!(fs::read(saved).unwrap() == before, "link target changed");
}

#[test]
fn managed_commands_require_an_id_and_explicit_resume_consent() {
    let id = "run-0123456789abcdef0123456789abcdef";
    let digest = "f".repeat(64);

    for args in [
        &["resume", id][..],
        &["candidate", "./path"],
        &["candidate"],
        &["run", "propose", "--allow-codex", "--out", "out"],
        &[
            "run",
            "propose",
            "--allow-provider",
            "claude",
            "--out",
            "out",
        ],
        &[
            "run",
            "propose",
            "--allow-provider",
            "any",
            "--environment",
            "op.toml",
            "--out",
            "out",
        ],
        &[
            "run",
            "propose",
            "--allow-provider",
            "codex",
            "--allow-codex",
            "--environment",
            "op.toml",
            "--out",
            "out",
        ],
        &[
            "run",
            "propose",
            "--allow-provider",
            "claude",
            "--allow-provider",
            "codex",
            "--environment",
            "op.toml",
            "--out",
            "out",
        ],
        &["resume", "--allow-provider", "claude", id],
        &["resume", "--environment", "op.toml", id],
        &[
            "resume",
            "--allow-provider",
            "claude",
            "--environment",
            "op.toml",
            "--allow-codex",
            id,
        ],
        &[
            "resume",
            "--allow-provider",
            "claude",
            "--environment",
            "op.toml",
            "--candidate-sha256",
            &digest,
            id,
        ],
        &[
            "resume",
            "--allow-provider",
            "claude",
            "--environment",
            "op.toml",
            "./path",
        ],
        &["resume", "--allow-codex", id],
        &[
            "resume",
            "--allow-codex",
            "--environment",
            "op.toml",
            "--trust-local",
            id,
        ],
        &["resume", "--environment", "op.toml", "--trust-local", id],
        &[
            "resume",
            "--environment",
            "op.toml",
            "--allow-codex",
            "--candidate-sha256",
            &digest,
            id,
        ],
        &["resume", "--candidate-sha256", &digest, id],
        &["resume", "--trust-local", "--candidate-sha256", "xyz", id],
        &[
            "resume",
            "--trust-local",
            "--candidate-sha256",
            &digest,
            "./path",
        ],
        &[
            "resume",
            "--allow-codex",
            "--environment",
            "op.toml",
            "./path",
        ],
        &["run", "proposal.json", "--out", "result", "--json"],
        &[
            "run",
            "proposal.json",
            "--out",
            "result",
            "--project",
            "tho.toml",
        ],
        &[
            "run",
            "./proposal",
            "--out",
            "result",
            "--environment",
            "operator.toml",
        ],
        &["daemon", "stop", "--force"],
        &["list", "--detach"],
        &["list", "--limit", "0"],
        &["list", "--limit", "101"],
        &["list", "--before", "invalid"],
        &["attach", "--cancel"],
        &["attach", "invalid"],
        &["pause", "invalid"],
        &["cancel", "invalid"],
        &[
            "run",
            "proposal.json",
            "--out",
            "result",
            "--foreground",
            "--detach",
        ],
        &[
            "run",
            "proposal.json",
            "--out",
            "result",
            "--foreground",
            "--json",
        ],
    ] {
        let output = bin(args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }

    for command in ["list", "daemon", "attach", "pause", "cancel", "candidate"] {
        let help = bin(&[command, "--help"]);
        assert!(help.status.success() && help.stderr.is_empty());
        assert!(
            !String::from_utf8(help.stdout)
                .unwrap()
                .contains("daemon serve")
        );
    }
}

#[test]
fn a_worker_requires_operator_selection_and_an_unambiguous_assignment() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    inspect(root, &["init"]);
    let campaign = root.join("ordered.toml");
    let assignment = r#"version = 1
evaluator = "dedup"
[assignment]
question = "Can a set preserve order?"
revision = "0123456789abcdef0123456789abcdef01234567"
output = "candidate.go"
"#;
    fs::write(&campaign, assignment).unwrap();
    let run = ["run", "ordered", "--detach", "--out", "answer"];
    let operator = ["--environment", "operator.toml"];
    let selected = [&run[..], &operator[..]].concat();
    let denied = |args: &[&str], reason: &str| {
        let result = offline(root, args);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(
            result.stdout.is_empty() && String::from_utf8_lossy(&result.stderr).contains(reason),
            "{result:?}"
        );
        for name in [".tho", "answer", ".answer.tho", "executed"] {
            assert!(!root.join(name).exists());
        }
    };

    for args in [&["validate"][..], &["plan", "ordered"], &run, &selected] {
        denied(args, "enable a scripted worker");
    }

    let env = root.join("operator.toml");

    for setting in [
        "worker = 'automatic'",
        "command = 'touch executed'",
        "worker = 'scripted-ordered'\nnetwork = true",
        "worker = 'scripted-ordered'\n[providers.claude]\nmodel='hidden'",
        "worker = 'scripted-sorted'\n[providers.codex]\nargs=['hidden']",
        "worker = 'claude'\n[claude]\nexecutable='fixture'\nmodel='claude-sonnet-4-6'\ncli_version='2.1.353'",
        "worker = 'missing'\n[providers.claude]\nexecutable='fixture'\ncli_version='2.1.353'",
        "worker = 'one'\n[agents.one]\nprovider='claude'\nmodel='claude-opus-4-6'",
        "worker = 'one'\n[providers.claude]\nexecutable='fixture'\ncli_version='2.1.353'\n[agents.one]\nprovider='claude'\nmodel='sonnet'",
        "worker = 'one'\n[providers.claude]\nexecutable='fixture'\ncli_version='2.1.353'\n[agents.one]\nprovider='claude'\nmodel='claude-sonnet-4-6'\nargs=['--tools','default']",
    ] {
        fs::write(&env, format!("version = 1\n{setting}")).unwrap();
        denied(&selected, "operator.toml");
    }

    fs::write(&env, "version = 1\nworker = 'scripted-ordered'").unwrap();
    denied(
        &[&selected[..], &["--allow-codex"]].concat(),
        "Codex environment",
    );
    assert!(inspect(root, &["run", "--help"]).contains("--allow-codex"));

    for command in ["run", "resume"] {
        let help = inspect(root, &[command, "--help"]);
        assert!(
            help.contains("--allow-provider") && help.contains("claude") && help.contains("codex")
        );
    }

    assert!(inspect(root, &["resume", "--help"]).contains("--candidate-sha256"));

    for (field, reason) in [
        ("candidate = 'ordered.go'", "choose either"),
        ("claim = 'known'", "choose either"),
        ("candidate = 'ordered.go'\nclaim = 'known'", "choose either"),
        ("worker = 'scripted-sorted'", "unknown field"),
        ("command = 'touch executed'", "unknown field"),
    ] {
        fs::write(&campaign, format!("{field}\n{assignment}")).unwrap();
        denied(&selected, reason);
    }

    for changed in [
        assignment.replace("candidate.go", "../candidate.go"),
        assignment.replace("0123456789abcdef0123456789abcdef01234567", "HEAD"),
        assignment.replace("Can a set preserve order?", " "),
        format!("{assignment}requirements = 'A different task'"),
        format!("{assignment}runtime = 'scripted-ordered'"),
        format!("{assignment}max_attempts = 3"),
    ] {
        fs::write(&campaign, changed).unwrap();
        denied(&selected, "ordered.toml");
    }

    let help = inspect(root, &["retry", "--help"]);
    assert!(help.contains("--trust-local") && help.contains("ATTEMPT_ID"));
    assert_eq!(
        offline(
            root,
            &["retry", "run-0123456789abcdef0123456789abcdef", "x"]
        )
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn preflight_checks_only_the_selected_login_and_never_prints_native_output() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let args = ["preflight", "claude", "--environment", "operator.toml"];
    let help = inspect(root, &["preflight", "--help"]);
    assert!(help.contains("login") && help.contains("currently claude"));

    for invalid in [
        &args[..1],
        &args[..2],
        &["preflight", "any", "--environment", "operator.toml"],
        // A test-only protocol. No released build may offer it.
        &["preflight", "echo", "--environment", "operator.toml"],
    ] {
        assert_eq!(offline(root, invalid).status.code(), Some(2));
    }

    fs::write(
        root.join("operator.toml"),
        r#"version=1
worker="claude"
[providers.claude]
executable="fixture"
cli_version="2.1.353"
[agents.claude]
provider = "claude"
model="claude-sonnet-4-6"
"#,
    )
    .unwrap();
    let fixture = root.join("fixture");
    fs::write(
        &fixture,
        include_bytes!("../src/experiment/tests/interruptions/daemon/generated/provider.sh"),
    )
    .unwrap();
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("mode"), "normal").unwrap();
    fs::write(
        root.join(if cfg!(target_os = "macos") {
            "require-user"
        } else {
            "omit-user"
        }),
        "",
    )
    .unwrap();
    let preflight = || {
        Command::new(env!("CARGO_BIN_EXE_tho"))
            .args(args)
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("USER", "private-marker")
            .env("ANTHROPIC_API_KEY", "private-marker")
            .env("PATH", root)
            .output()
            .unwrap()
    };
    let allowed = preflight();
    assert!(allowed.status.success() && allowed.stderr.is_empty());
    assert_eq!(
        allowed.stdout,
        b"Claude Code subscription authentication confirmed. No generation authorized\n"
    );
    fs::write(root.join("status-json"), r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty","apiKeySource":"/login managed key","subscriptionType":null,"email":"private-marker"}"#).unwrap();
    let refused = preflight();
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(
        refused.stderr,
        b"tho: Claude Code subscription authentication unconfirmed. Generation was not started\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("preflights")).unwrap(),
        "status\nstatus\n"
    );
    for file in ["workers", "prompt", ".tho", "publications"] {
        assert!(!root.join(file).exists());
    }
}
