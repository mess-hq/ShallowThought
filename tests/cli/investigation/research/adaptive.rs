//! Both role contracts and the shared budget are visible before consent.

use super::*;

#[test]
fn adaptive_requires_its_own_plan_and_matching_named_grant() {
    let tmp = research_project();
    let dir = tmp.path();
    let path = dir.join("quoting.toml");
    fs::write(&path, format!("{CAMPAIGN}\npolicy = 'challenge-v1'")).unwrap();
    let old = plan(dir);
    fs::write(&path, format!("{CAMPAIGN}\npolicy = 'adaptive-v1'")).unwrap();
    let preview = plan(dir);
    let policy = &preview["effective"]["investigation"]["research"];
    let auth = &preview["authorization"];
    assert_ne!(preview["plan_id"], old["plan_id"]);
    assert_eq!(preview["effective"]["steps"], old["effective"]["steps"]);
    assert_eq!(preview["effective"]["budget_seconds"], 300);
    assert_eq!(policy["max_probes"], 4);
    assert_eq!(auth["slots"], 1);
    assert_eq!(auth["max_model_calls"], 4);
    assert_eq!(auth["max_worker_attempts"], 2);
    assert_eq!(auth["max_director_attempts"], 2);
    assert_eq!(auth["director"], policy["director"]);
    assert_eq!(policy["director"]["max_reply_bytes"], 4096);
    assert_eq!(policy["director"]["max_reason_bytes"], 256);
    assert_eq!(policy["request_version"], 3);
    assert_eq!(policy["max_request_bytes"], 98304);
    let text = inspect(dir, &["plan", "quoting", "--environment", "operator.toml"]);

    for phrase in [
        "adaptive-v1",
        "2 worker attempts",
        "2 director attempts",
        "One slot",
        "4 distinct probes",
        "fresh process",
        "downtime",
        "300 s",
        "minimax-v1",
        "no sandbox",
        "--allow-provider codex",
        "--approve-plan",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }

    for key in ["instructions_sha256", "schema_sha256"] {
        assert_ne!(policy["director"][key], policy[key]);
        assert!(text.contains(policy["director"][key].as_str().unwrap()));
        assert!(text.contains(policy[key].as_str().unwrap()));
    }

    let base = [
        "run",
        "quoting",
        "--environment",
        "operator.toml",
        "--out",
        "result",
        "--detach",
    ];
    let old_id = old["plan_id"].as_str().unwrap();
    let id = preview["plan_id"].as_str().unwrap();

    for flags in [
        &["--allow-provider", "codex"][..],
        &["--approve-plan", id],
        &["--approve-plan", old_id, "--allow-provider", "codex"],
        &["--approve-plan", id, "--allow-provider", "claude"],
        &["--approve-plan", id, "--allow-codex"],
    ] {
        let out = offline(dir, &[&base[..], flags].concat());
        assert_eq!(out.status.code(), Some(2), "{flags:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
    }

    for command in ["run", "plan", "verify", "resume"] {
        assert!(
            inspect(dir, &[command, "--help"])
                .to_lowercase()
                .contains("adaptive-v1")
        );
    }

    untouched(dir);
}

#[test]
fn adaptive_refuses_incompatible_plans_during_preview() {
    let tmp = research_project();
    let root = tmp.path();
    let campaign = format!("{CAMPAIGN}\npolicy = 'adaptive-v1'\n");

    for invalid in [
        format!("{campaign}synthesis = 'brief-v1'"),
        format!("{campaign}max_director_attempts = 3"),
        format!("{campaign}max_probes = 6"),
        format!("{campaign}director = 'other'"),
        format!("{campaign}\n[investigation.predictions]\nx = {{one=[1]}}"),
        campaign.replace("budget_seconds = 300", "budget_seconds = 301"),
        campaign.replace("adaptive-v1", "adaptive-v2"),
    ] {
        fs::write(root.join("quoting.toml"), &invalid).unwrap();

        for args in [&["validate"][..], &["plan", "quoting"]] {
            let output = offline(root, &[args, &["--environment", "operator.toml"]].concat());
            assert_eq!(output.status.code(), Some(1), "{invalid}");
            assert!(output.stdout.is_empty());
        }
    }

    untouched(root);
}
