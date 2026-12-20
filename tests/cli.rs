//! End-to-end tests of the `tho` binary.

use std::process::{Command, Output};

fn bin(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tho"))
        .args(args)
        .output()
        .expect("binary runs")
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
    assert_eq!(std::fs::read(db).unwrap(), before);
}

#[test]
fn managed_commands_require_an_id_and_explicit_resume_consent() {
    for args in [
        &["resume", "run-0123456789abcdef0123456789abcdef"][..],
        &["run", "proposal.json", "--out", "result", "--json"],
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
    for command in ["list", "daemon", "attach", "pause", "cancel"] {
        let help = bin(&[command, "--help"]);
        assert!(help.status.success() && help.stderr.is_empty());
        assert!(
            !String::from_utf8(help.stdout)
                .unwrap()
                .contains("daemon serve")
        );
    }
}
