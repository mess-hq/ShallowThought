//! Offline authorization is identical in validate and plan, including
//! effective options and the separate upper bounds on checks and calls.

use super::*;

const CLAUDE: &str = include_str!("../../../../examples/research-follow-up/claude.toml");

#[test]
fn validate_and_plan_show_the_exact_grants_for_each_mode_without_children() {
    let tmp = research_project();
    let dir = tmp.path();
    let codex = format!("{OPERATOR}\noptions = {{reasoning_effort = 'high'}}");
    let operator = dir.join("operator.toml");
    let campaign = dir.join("quoting.toml");

    for (extra, calls, version) in [
        ("", 1, 7),
        ("policy='challenge-v1'", 3, 8),
        ("policy='adaptive-v1'", 4, 11),
        ("policy='challenge-v1'\nsynthesis='brief-v1'", 4, 9),
    ] {
        fs::write(&campaign, format!("{CAMPAIGN}\n{extra}")).unwrap();
        let mut ids = Vec::new();

        for (settings, provider, model, cli, checks) in [
            (codex.as_str(), "codex", "offline-double", "0.179.0", 0),
            (CLAUDE, "claude", "claude-sonnet-4-6", "2.1.353", calls),
        ] {
            fs::write(&operator, settings).unwrap();
            let validation = inspect(
                dir,
                &["validate", "--environment", "operator.toml", "--json"],
            );
            assert!(!validation.contains("research-double"));
            let json: Value = serde_json::from_str(&validation).unwrap();
            let checked = &json["campaigns"]["quoting"];
            let preview = plan(dir);
            let auth = &preview["authorization"];
            let policy = &preview["effective"]["investigation"]["research"];
            let id = preview["plan_id"].as_str().unwrap();
            assert_eq!(checked["plan_id"], id);
            assert_eq!(checked["authorization"], *auth);
            assert_eq!(
                checked["investigation"],
                preview["effective"]["investigation"]
            );
            assert_eq!(checked["budget_seconds"], 300);
            assert_eq!(
                auth["record_version"],
                if checks == 0 || version == 11 {
                    version
                } else {
                    10
                }
            );
            assert_eq!(auth["runtime"], policy["runtime"]);
            assert_eq!(auth["runtime"]["runtime"], provider);
            assert_eq!(auth["sends"], policy["disclosure"]);
            assert_eq!(auth["max_model_calls"], calls);
            assert_eq!(auth["max_login_checks"], checks);
            assert_eq!(auth["login_checked"], false);
            assert_eq!(auth["login_check"].is_string(), checks > 0);
            assert_eq!(auth["research"], format!("--allow-provider {provider}"));
            assert_eq!(auth["evaluation"], format!("--approve-plan {id}"));
            assert_eq!(auth["fresh_tool_free_reply"], true);

            if checks == 0 {
                assert_eq!(auth["runtime"]["codex"]["reasoning_effort"], "high");
            } else {
                assert_eq!(auth["runtime"]["provider"]["policy"], "restricted-print-v2");
            }

            for command in [&["validate"][..], &["plan", "quoting"]] {
                let text = inspect(
                    dir,
                    &[command, &["--environment", "operator.toml"]].concat(),
                );

                for expected in [
                    auth["sends"].as_str().unwrap(),
                    auth["evaluation"].as_str().unwrap(),
                    auth["research"].as_str().unwrap(),
                    auth["login_requirement"].as_str().unwrap(),
                    auth["controls"].as_str().unwrap(),
                    auth["login_check"]
                        .as_str()
                        .unwrap_or("reasoning effort high"),
                    model,
                    cli,
                    &format!("{calls} model call"),
                    &format!("{checks} private login check"),
                ] {
                    assert!(text.contains(expected), "missing {expected} in {text}");
                }
            }

            ids.push(id.to_owned());
            untouched(dir);
        }

        assert_ne!(ids[0], ids[1]);
    }
}

#[test]
fn a_scripted_worker_cannot_take_a_research_grant() {
    let tmp = research_project();
    let dir = tmp.path();
    let id = plan(dir)["plan_id"].as_str().unwrap().to_owned();
    for worker in ["scripted-ordered", "scripted-sorted"] {
        fs::write(
            dir.join("operator.toml"),
            format!("version=1\nworker='{worker}'"),
        )
        .unwrap();

        for command in [&["validate"][..], &["plan", "quoting"]] {
            let out = offline(
                dir,
                &[command, &["--environment", "operator.toml"]].concat(),
            );
            assert!(!out.status.success());
            assert!(String::from_utf8_lossy(&out.stderr).contains("eligible Codex or Claude Code"));
        }

        let out = offline(
            dir,
            &[
                "run",
                "quoting",
                "--out",
                "result",
                "--approve-plan",
                &id,
                "--allow-provider",
                "claude",
                "--environment",
                "operator.toml",
                "--detach",
            ],
        );
        assert_eq!(out.status.code(), Some(2));
        untouched(dir);
    }
}

#[test]
fn paired_resume_requires_readable_matching_settings_before_contacting_the_owner() {
    let tmp = research_project();
    let dir = tmp.path();
    let id = "run-0123456789abcdef0123456789abcdef";
    let base = [
        "resume",
        "--trust-local",
        "--allow-provider",
        "claude",
        id,
        "--environment",
    ];
    let result = offline(dir, &[&base[..], &["missing.toml"]].concat());
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("missing.toml"));
    let result = offline(dir, &[&base[..], &["operator.toml"]].concat());
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("--allow-provider claude"));
    untouched(dir);
}
