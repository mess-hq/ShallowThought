//! Both grants must match the offline preview before a daemon can start.

#[path = "research/adaptive.rs"]
mod adaptive;
#[path = "research/providers.rs"]
mod providers;
#[path = "research/synthesis.rs"]
mod synthesis;

use super::*;

const CAMPAIGN: &str = include_str!("../../../examples/research-follow-up/quoting.toml");
const OPERATOR: &str = include_str!("../../../examples/research-follow-up/operator.toml");

fn research_project() -> tempfile::TempDir {
    let tmp = project();
    fs::write(tmp.path().join("operator.toml"), OPERATOR).unwrap();
    fs::write(tmp.path().join("quoting.toml"), CAMPAIGN).unwrap();
    tmp
}

fn plan(dir: &Path) -> Value {
    let text = inspect(
        dir,
        &[
            "plan",
            "quoting",
            "--environment",
            "operator.toml",
            "--json",
        ],
    );
    assert!(!text.contains("research-double"));
    serde_json::from_str(&text).unwrap()
}

fn untouched(dir: &Path) {
    for name in [".tho", ".result.tho", "result", "unexpected"] {
        assert!(!dir.join(name).exists(), "{name}");
    }
}

#[test]
fn disclosure_and_limits_are_reviewable_without_a_worker_or_go() {
    let tmp = research_project();
    let dir = tmp.path();
    inspect(dir, &["validate", "--environment", "operator.toml"]);
    let preview = plan(dir);
    let spec = &preview["effective"]["investigation"];
    assert!(spec.get("predictions").is_none());
    assert_eq!(spec["rule"], "minimax-v1");
    assert_eq!(preview["probes"].as_array().unwrap().len(), 3);
    let policy = &spec["research"];
    assert_eq!(policy["runtime"]["codex"]["model"], "offline-double");
    assert_eq!(policy["runtime"]["codex"]["sandbox"], "read-only");
    assert_eq!(policy["request_version"], 1);
    assert_eq!(policy["response_version"], 1);
    assert_eq!(policy["max_attempts"], 1);
    assert_eq!(policy["max_probes"], 2);
    assert_eq!(policy["max_reply_bytes"], 32768);
    assert_eq!(policy["max_prediction_bytes"], 1024);

    for key in ["instructions_sha256", "schema_sha256"] {
        assert_eq!(policy[key].as_str().unwrap().len(), 64);
    }

    assert_eq!(preview["effective"]["budget_seconds"], 300);
    assert_eq!(preview["timing"], "never");
    assert_eq!(preview["authorization"]["login_checked"], false);
    assert_eq!(preview["authorization"]["sends"], policy["disclosure"]);
    let text = inspect(dir, &["plan", "quoting", "--environment", "operator.toml"]);

    for expected in [
        "--approve-plan",
        "--allow-provider codex",
        "minimax-v1",
        "line-feed",
        "euro",
        "unused probe IDs and inputs",
        "offline-double",
        "read-only",
        "32768",
        "300 s",
        "disabled",
        "big-endian",
        "UTF-8",
        "baseline",
        "candidate",
        "evaluator",
        "evaluate.sh",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }

    untouched(dir);
}

#[test]
fn neither_grant_alone_nor_both_grants_for_another_plan_can_start_work() {
    let tmp = research_project();
    let dir = tmp.path();
    let preview = plan(dir);
    let id = preview["plan_id"].as_str().unwrap();
    let base = [
        "run",
        "quoting",
        "--out",
        "result",
        "--detach",
        "--environment",
        "operator.toml",
    ];
    let approve = ["--approve-plan", id];
    let grant = ["--allow-provider", "codex"];

    let refused = |flags: &[&str]| {
        let output = offline(dir, &[&base[..], flags].concat());
        assert_eq!(output.status.code(), Some(2), "{flags:?}: {output:?}");
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
        untouched(dir);
    };

    refused(&[]);
    refused(&grant);
    refused(&approve);
    refused(&[&approve[..], &["--allow-provider", "claude"]].concat());
    refused(&[&approve[..], &["--allow-codex"]].concat());
    let both = [&approve[..], &grant].concat();

    for (file, edit) in [
        (
            "quoting.toml",
            CAMPAIGN.replace("Preserve the input", "Preserve all input bytes"),
        ),
        (
            "quoting.toml",
            CAMPAIGN.replace("big-endian", "little-endian"),
        ),
        (
            "quoting.toml",
            CAMPAIGN.replace("related character", "different input"),
        ),
        ("quoting.toml", CAMPAIGN.replace("300", "299")),
        (
            "operator.toml",
            OPERATOR.replace("offline-double", "another"),
        ),
        (
            "operator.toml",
            OPERATOR.replace("research-double", "other-double"),
        ),
        ("operator.toml", OPERATOR.replace("0.179.0", "0.180.0")),
        ("candidate.go", "another implementation".into()),
        ("contract.json", CONTRACT.replace("0, 1, 10", "0, 1, 13")),
        ("baseline.go", "different reference".into()),
        ("evaluator.go", "different evaluator".into()),
        ("evaluate.sh", "different launcher".into()),
        ("quoting.toml", TOML.into()),
    ] {
        let path = dir.join(file);
        let original = fs::read(&path).unwrap();
        fs::write(&path, edit).unwrap();
        assert_ne!(plan(dir)["plan_id"], id, "{file}");
        refused(&both);
        fs::write(path, original).unwrap();
    }

    fs::write(dir.join("operator.toml"), format!("# comment\n{OPERATOR}")).unwrap();
    assert_eq!(plan(dir)["plan_id"], id);
    fs::write(dir.join("quoting.toml"), TOML).unwrap();
    let fixed = plan(dir);
    refused(&[
        "--approve-plan",
        fixed["plan_id"].as_str().unwrap(),
        "--allow-provider",
        "codex",
    ]);
}

#[test]
fn the_campaign_cannot_supply_its_own_provider_policy_or_answers() {
    let tmp = research_project();
    let dir = tmp.path();
    assert_eq!(offline(dir, &["plan", "quoting"]).status.code(), Some(1));

    for invalid in [
        format!("{CAMPAIGN}\nmodel='other'"),
        format!("{CAMPAIGN}\nmax_attempts=2"),
        format!("{CAMPAIGN}\n[investigation.predictions]\nanswer={{combined=[1]}}"),
        CAMPAIGN.replace("framing =", "missing ="),
        CAMPAIGN.replace("requirements =", "requirements = ' '\n#"),
        CAMPAIGN.replace("Return the full builder.", &"x".repeat(4096)),
        CAMPAIGN.replace("300", "301"),
    ] {
        fs::write(dir.join("quoting.toml"), invalid).unwrap();
        assert_eq!(
            offline(dir, &["validate", "--environment", "operator.toml"])
                .status
                .code(),
            Some(1)
        );
    }

    untouched(dir);
}

#[test]
fn a_contract_whose_full_predictions_cannot_fit_a_reply_is_refused_at_preview() {
    let tmp = research_project();
    let dir = tmp.path();
    let original: Value = serde_json::from_str(CONTRACT).unwrap();

    // Each reference output needs just over 4 KiB of JSON. Two rows over
    // three unused probes fit in 32 KiB. A fourth probe cannot.
    let write = |unused: u8| {
        let mut contract = original.clone();
        let first = contract["cases"][0].clone();
        let others = (0..unused).map(
            |n| json!({"name": format!("long-{n}"), "input": [n], "expected": vec![255; 1024]}),
        );
        contract["cases"] = std::iter::once(first).chain(others).collect();
        fs::write(dir.join("contract.json"), contract.to_string()).unwrap();
    };

    write(3);
    assert_eq!(plan(dir)["probes"].as_array().unwrap().len(), 4);
    write(4);

    for command in [&["plan", "quoting"][..], &["validate"]] {
        let output = offline(
            dir,
            &[command, &["--environment", "operator.toml"]].concat(),
        );
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{command:?}: {error}");
        assert!(
            error.contains("reply bytes and the limit is 32768"),
            "{error}"
        );
    }

    untouched(dir);
}

#[test]
fn challenge_requires_a_new_review_of_all_conditional_work() {
    let tmp = research_project();
    let dir = tmp.path();
    let prior = plan(dir);
    let path = dir.join("quoting.toml");
    let challenge = format!("{CAMPAIGN}\npolicy = 'challenge-v1'\n");
    fs::write(&path, &challenge).unwrap();
    let preview = plan(dir);
    check_challenge_preview(dir, &preview, &prior);

    for command in ["run", "resume"] {
        let help = inspect(dir, &[command, "--help"]);
        assert!(help.contains("up to three with challenge-v1"));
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
    let id = preview["plan_id"].as_str().unwrap();
    let previous = prior["plan_id"].as_str().unwrap();

    for flags in [
        &["--allow-provider", "codex"][..],
        &["--approve-plan", id],
        &["--approve-plan", previous, "--allow-provider", "codex"],
        &["--approve-plan", id, "--allow-codex"],
        &["--approve-plan", id, "--allow-provider", "claude"],
    ] {
        let output = offline(dir, &[&base[..], flags].concat());
        assert_eq!(output.status.code(), Some(2), "{flags:?}");
        assert!(output.stdout.is_empty());
    }

    for invalid in [
        challenge.replace("challenge-v1", "challenge-v2"),
        format!("{challenge}\nmax_attempts = 4"),
        format!("{challenge}\nmax_probes = 5"),
    ] {
        fs::write(&path, invalid).unwrap();
        assert_eq!(
            offline(dir, &["validate", "--environment", "operator.toml"])
                .status
                .code(),
            Some(1)
        );
    }

    untouched(dir);
}

fn check_challenge_preview(dir: &Path, preview: &Value, prior: &Value) {
    let policy = &preview["effective"]["investigation"]["research"];
    let previous = &prior["effective"]["investigation"]["research"];

    for key in ["disclosure", "schema_sha256", "instructions_sha256"] {
        assert_ne!(policy[key], previous[key]);
    }

    assert_ne!(preview["plan_id"], prior["plan_id"]);
    assert_eq!(policy["request_version"], 2);
    assert_eq!(policy["response_version"], 2);
    assert_eq!(policy["max_attempts"], 3);
    assert_eq!(policy["max_probes"], 4);
    assert_eq!(policy["max_request_bytes"], 131072);
    assert_eq!(policy["max_reply_bytes"], 32768);
    assert_eq!(preview["authorization"]["max_worker_attempts"], 3);
    assert_eq!(preview["authorization"]["max_experiments"], 4);
    assert_eq!(preview["authorization"]["login_checked"], false);
    assert_eq!(
        preview["effective"]["steps"],
        json!([
            "version",
            "baseline",
            "candidate",
            "follow-up-baseline",
            "follow-up-candidate",
            "challenge-baseline",
            "challenge-candidate",
            "reopen-baseline",
            "reopen-candidate"
        ])
    );
    let text = inspect(dir, &["plan", "quoting", "--environment", "operator.toml"]);

    for phrase in [
        "challenge-v1",
        "3 sequential turns",
        "4 distinct probes",
        "reopen once",
        "No billing cap",
        "downtime",
        "contradiction witnesses",
        "--allow-provider codex",
        "--approve-plan",
        "no sandbox",
    ] {
        assert!(text.contains(phrase), "{phrase}");
    }
}
