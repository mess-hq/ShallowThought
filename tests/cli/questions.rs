//! A malformed request must not turn private arguments into diagnostics.

use super::offline;
use serde_json::Value;

const ID: &str = "proposal-0123456789abcdef0123456789abcdef";
const PRIVATE: &str = "PRIVATE_CREDENTIAL";

#[test]
fn research_errors_use_only_stderr_and_safe_locators() {
    let digest = "b".repeat(64);
    let path = "SECRET_PATH/question.toml";
    check_errors(&[
        (
            2,
            "usage",
            &["plan", path, "--json", "--PRIVATE_CREDENTIAL"],
        ),
        (
            2,
            "usage",
            &["plan", "--json", "--environment", PRIVATE, path],
        ),
        (2, "usage", &["run", path, "--request", "--json"]),
        (
            2,
            "usage",
            &["run", path, "--request", PRIVATE, "--json", "--detach"],
        ),
        (
            2,
            "planning_grant_required",
            &["run", "--json", "--request", ID, "--detach", path],
        ),
        (
            2,
            "usage",
            &["status", ID, "--json", "--PRIVATE_CREDENTIAL"],
        ),
        (
            2,
            "usage",
            &["history", ID, "evidence", "--sha256", "--json"],
        ),
        (
            2,
            "usage",
            &["history", ID, "evidence", "--json", "--sha256", PRIVATE],
        ),
        (2, "usage", &["history", ID, "evidence", "--json"]),
        (
            2,
            "usage",
            &["history", ID, "raw", "--json", "--sha256", &digest],
        ),
        (
            2,
            "usage",
            &["history", ID, "attachments", "--json", "--sha256", &digest],
        ),
        (
            2,
            "usage",
            &[
                "history", ID, "evidence", "1", "--json", "--sha256", &digest,
            ],
        ),
        (
            2,
            "usage",
            &["experiment", "--grant-experiment", PRIVATE, ID, "--json"],
        ),
        (
            2,
            "experiment_grant_required",
            &["experiment", ID, "--detach", "--json"],
        ),
        (1, "preview_failed", &["plan", path, "--json"]),
        (1, "request_not_found", &["status", ID, "--json"]),
        (1, "request_not_found", &["experiment", ID, "--json"]),
        (
            1,
            "evidence_not_found",
            &["history", ID, "evidence", "--sha256", &digest, "--json"],
        ),
    ]);
}

#[test]
fn a_rejected_option_before_the_question_locator_keeps_the_json_boundary() {
    let digest = "b".repeat(64);
    let path = "SECRET_PATH/question.toml";
    check_errors(&[
        (2, "usage", &["plan", "--json", "--out", "result", path]),
        (
            2,
            "usage",
            &["plan", "--PRIVATE_CREDENTIAL", "arg", path, "--json"],
        ),
        (2, "usage", &["run", "--json", "--out", "result", path]),
        (2, "usage", &["status", "--json", "--sha256", &digest, ID]),
        (
            2,
            "usage",
            &["status", "--PRIVATE_CREDENTIAL", "arg", ID, "--json"],
        ),
        (2, "usage", &["history", "--bad", "arg", ID, "--json"]),
        (2, "usage", &["experiment", "--bad", "arg", ID, "--json"]),
    ]);
}

fn check_errors(cases: &[(i32, &str, &[&str])]) {
    let home = tempfile::tempdir().unwrap();

    for &(code, reason, args) in cases {
        let out = offline(home.path(), args);
        assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
        assert!(out.stdout.is_empty());
        let text = String::from_utf8(out.stderr).unwrap();
        assert_eq!(text.lines().count(), 1, "{args:?}");

        for private in [PRIVATE, "SECRET_PATH", home.path().to_str().unwrap()] {
            assert!(!text.contains(private));
        }

        let error: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(error["schema_version"], 1);
        assert_eq!(error["kind"], "error");
        assert_eq!(error["exit_code"], code);
        assert_eq!(error["reason_code"], reason, "{error}");

        if args.contains(&ID) {
            assert_eq!(error["request_id"], ID, "{args:?}");
        } else {
            assert!(error["request_id"].is_null());
        }

        assert!(error.get("recommendation").is_none());
    }
}

#[test]
fn campaign_flags_and_explicit_help_keep_their_own_output() {
    let home = tempfile::tempdir().unwrap();

    for args in [
        &[
            "plan",
            "ordered",
            "--environment",
            "profile.toml",
            "--json",
            "--bad",
        ][..],
        &["run", "job.json", "--project", "tho.toml", "--json"],
        &[
            "plan",
            "--json",
            "--environment",
            "profile.toml",
            "ordered",
            "--bad",
        ],
        &[
            "run",
            "--json",
            "--project",
            "tho.toml",
            "job.json",
            "--bad",
        ],
        &[
            "status",
            "--json",
            "--bad",
            "./proposal-0123456789abcdef0123456789abcdef",
        ],
        &["verify", "bundle", "--json", "--details"],
        &["experiment", ID, "--", "--json"],
    ] {
        let out = offline(home.path(), args);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8(out.stderr).unwrap().contains("Usage:"));
    }

    let help = offline(home.path(), &["history", "--json", "--help"]);
    assert!(help.status.success() && help.stderr.is_empty());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("research JSON v1")
    );
}
