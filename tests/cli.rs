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
fn no_arguments_prints_usage_to_stderr() {
    let out = bin(&[]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("Usage: tho "), "{stderr}");
}

#[test]
fn experiment_help_and_usage_follow_existing_stream_contracts() {
    for command in ["run", "replay"] {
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
