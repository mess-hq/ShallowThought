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
