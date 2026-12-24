//! Preview, approval and offline verification through the executable.

#[path = "investigation/research.rs"]
mod research;

use std::os::unix::fs::PermissionsExt;

use super::*;
use serde_json::{Value, json};

const TOML: &str = include_str!("../../examples/follow-up/quoting.toml");
const CONTRACT: &str = include_str!("../../examples/follow-up/contract.json");

pub(super) fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();

    for (file, text) in [
        (
            "tho.toml",
            include_str!("../../examples/follow-up/tho.toml"),
        ),
        (
            "strings.toml",
            include_str!("../../examples/follow-up/strings.toml"),
        ),
        ("quoting.toml", TOML),
        ("contract.json", CONTRACT),
        ("baseline.go", "trusted reference"),
        ("candidate.go", "trusted candidate"),
        ("evaluator.go", "trusted evaluator"),
        ("evaluate.sh", "echo started > unexpected; exit 1"),
    ] {
        fs::write(tmp.path().join(file), text).unwrap();
    }

    tmp
}

fn preview(dir: &Path) -> Value {
    serde_json::from_str(&inspect(dir, &["plan", "quoting", "--json"])).unwrap()
}

fn unresolved_copy() -> tempfile::TempDir {
    let tmp = project();
    let root = tmp.path();
    let plan = preview(root);

    // Admission fingerprints both tools. The fixture launcher exits
    // before using either one, leaving a valid unresolved investigation.
    for name in ["go", "mv"] {
        let tool = root.join(name);
        fs::write(&tool, "#!/bin/sh\nexit 99\n").unwrap();
        fs::set_permissions(tool, fs::Permissions::from_mode(0o700)).unwrap();
    }

    let run = Command::new(env!("CARGO_BIN_EXE_tho"))
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", root)
        .args([
            "run",
            "quoting",
            "--approve-plan",
            plan["plan_id"].as_str().unwrap(),
            "--foreground",
            "--out",
            "result",
        ])
        .output()
        .unwrap();
    let stopped = offline(root, &["daemon", "stop"]);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    assert!(stopped.status.success(), "{run:?}, {stopped:?}");
    assert!(root.join("result").is_dir(), "{run:?}");
    let copy = tempfile::tempdir().unwrap();
    fs::rename(root.join("result"), copy.path().join("bundle")).unwrap();
    copy
}

#[test]
fn verify_reads_an_unresolved_copy_without_the_project_or_daemon() {
    let copy = unresolved_copy();
    let root = copy.path();
    let summary = inspect(root, &["verify", "bundle"]);
    assert!(summary.contains("Result      UNRESOLVED") && summary.contains("Evidence    VERIFIED"));
    assert!(
        summary.contains("Replay      REFUSED") && summary.contains("No predictions were tested.")
    );
    let details = inspect(root, &["verify", "bundle", "--details"]);
    assert!(details.contains("Checks in order") && details.contains("reference  untested"));
    let report = fs::read_to_string(root.join("bundle/report.txt")).unwrap();
    assert_eq!(
        inspect(root, &["verify", "bundle", "--verbose"]),
        format!("VERIFIED — saved evidence only\n{}\n", report.trim_end())
    );
    let json = inspect(root, &["verify", "bundle", "--json"]);
    assert_eq!(
        serde_json::from_str::<Value>(&json).unwrap()["verdict"],
        "unresolved"
    );

    fs::write(root.join("bundle/report.txt"), format!("{report}\n")).unwrap();

    for flag in [None, Some("--details"), Some("--verbose"), Some("--json")] {
        let mut args = vec!["verify", "bundle"];
        args.extend(flag);
        let bad = offline(root, &args);
        assert_eq!(bad.status.code(), Some(1));
        assert!(bad.stdout.is_empty());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("report.txt"));
    }

    assert!(!root.join(".tho").exists());
}

#[test]
fn approval_covers_the_reviewed_inputs_predictions_and_budget_before_startup() {
    let tmp = project();
    let root = tmp.path();
    inspect(root, &["validate"]);
    let plan = preview(root);
    assert_eq!(plan["timing"], "never");
    assert_eq!(plan["authorization"]["max_experiments"], 2);
    assert_eq!(
        plan["effective"]["steps"],
        json!([
            "version",
            "baseline",
            "candidate",
            "follow-up-baseline",
            "follow-up-candidate"
        ])
    );
    assert_eq!(
        plan["probes"][0]["input"],
        json!([0, 0, 0, 4, 9, 239, 191, 189])
    );
    assert_eq!(plan["probes"].as_array().unwrap().len(), 3);
    let inquiry = &plan["effective"]["investigation"];
    assert_eq!(inquiry["first"], "combined");
    assert_eq!(inquiry["predictions"].as_object().unwrap().len(), 5);
    let text = inspect(root, &["plan", "quoting"]);

    for expected in [
        "--approve-plan",
        "minimax-v1",
        "line-feed",
        "euro",
        "disabled",
    ] {
        assert!(text.contains(expected), "{text}");
    }

    let base = ["run", "quoting", "--out", "result", "--detach"];
    let missing = offline(root, &base);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--approve-plan"));
    let approved = plan["plan_id"].as_str().unwrap();
    let submit = [&base[..], &["--approve-plan", approved]].concat();

    // A real, matching operator selection cannot extend a fixed-prediction plan.
    for (provider, settings) in [
        (
            "claude",
            include_str!("../../examples/research-follow-up/claude.toml"),
        ),
        (
            "codex",
            include_str!("../../examples/research-follow-up/operator.toml"),
        ),
    ] {
        fs::write(root.join("operator.toml"), settings).unwrap();
        let flags = [
            "--environment",
            "operator.toml",
            "--allow-provider",
            provider,
        ];
        let output = offline(root, &[&submit[..], &flags].concat());
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("only research campaigns"));
    }

    assert_eq!(
        offline(root, &[&submit[..], &["--allow-codex"]].concat())
            .status
            .code(),
        Some(2)
    );

    for (name, change) in [
        (
            "quoting.toml",
            TOML.split("[investigation]").next().unwrap().to_owned(),
        ),
        (
            "quoting.toml",
            TOML.replace("related character", "different input"),
        ),
        ("quoting.toml", TOML.replace("300", "299")),
        (
            "quoting.toml",
            TOML.replace("first = \"combined\"", "first = \"euro\""),
        ),
        ("quoting.toml", TOML.replace("110", "112")),
        ("contract.json", CONTRACT.replace("0, 1, 10", "0, 1, 11")),
        ("contract.json", CONTRACT.replace("92, 110", "92, 111")),
        ("candidate.go", "new source".into()),
        ("baseline.go", "new reference".into()),
        ("evaluator.go", "new evaluator".into()),
        ("evaluate.sh", "new launcher".into()),
    ] {
        let path = root.join(name);
        let original = fs::read(&path).unwrap();
        fs::write(&path, change).unwrap();
        assert_ne!(preview(root)["plan_id"], approved);
        let denied = offline(root, &submit);
        assert_eq!(denied.status.code(), Some(2));
        assert!(denied.stdout.is_empty());
        assert!(String::from_utf8_lossy(&denied.stderr).contains("--approve-plan"));
        fs::write(&path, original).unwrap();
    }

    fs::write(root.join("quoting.toml"), format!("# note\n{TOML}")).unwrap();
    assert_eq!(preview(root)["plan_id"], approved);
    assert!(!root.join(".tho").exists() && !root.join(".result.tho").exists());
}

#[test]
fn no_unbounded_or_incomplete_matrix_can_reach_execution() {
    let tmp = project();
    let root = tmp.path();
    let campaign = root.join("quoting.toml");
    let question = TOML.lines().find(|s| s.starts_with("question")).unwrap();
    let extras: String = (1..=12)
        .map(|i| {
            format!("\n[investigation.predictions.extra{i}]\ncombined=[]\nline-feed=[]\neuro=[]\n")
        })
        .collect();

    for invalid in [
        TOML.replace("minimax-v1", "minimax-v9"),
        TOML.replace("first = \"combined\"", "first = \"missing\""),
        TOML.replace("reference]", "BAD]"),
        TOML.replace("reference]", "tab-only]"),
        TOML.replace("110", "256"),
        TOML.replace("110", "-1"),
        TOML.replace("300", "301"),
        TOML.replace("300", "0"),
        TOML.replace("line-feed =", "spare ="),
        TOML.replacen("euro = [34, 226, 130, 172, 34]", "", 1),
        TOML.replace("question =", "branch = 'line-feed'\nquestion ="),
        TOML.replace(question, "question = ' '"),
        TOML.replace(question, &format!("question = '{}'", "a".repeat(4097))),
        TOML.split("[investigation.predictions.tab-only]")
            .next()
            .unwrap()
            .to_owned(),
        format!("{TOML}{extras}"),
        TOML.replace("[34, 92, 110, 34]", &format!("[{}]", "1,".repeat(1025))),
        format!("{TOML}\n[assignment]\nquestion='q'\nrevision='r'\noutput='f'"),
    ] {
        fs::write(&campaign, &invalid).unwrap();
        let refused = offline(root, &["validate"]);
        assert_eq!(refused.status.code(), Some(1), "{invalid}");
        assert!(refused.stdout.is_empty());
    }

    fs::write(&campaign, TOML).unwrap();

    for invalid in [
        CONTRACT.replace("line-feed", "combined"),
        CONTRACT.replace("line-feed", "not a name"),
        CONTRACT.replace("[0, 0, 0, 1, 10]", "null"),
        CONTRACT.replace("[34, 92, 110, 34]", "null"),
        CONTRACT.replace("[0, 0, 0, 1, 10]", &format!("[{}0]", "1,".repeat(1024))),
        CONTRACT.replace("[0, 0, 0, 1, 10]", "[0, 0, 0, 3, 226, 130, 172]"),
        CONTRACT.replace("92, 110", "92, 257"),
        CONTRACT.replace("0, 1, 10", "0, 1, -1"),
    ] {
        fs::write(root.join("contract.json"), invalid).unwrap();
        assert_eq!(offline(root, &["plan", "quoting"]).status.code(), Some(1));
    }

    assert!(!root.join(".tho").exists());
}
