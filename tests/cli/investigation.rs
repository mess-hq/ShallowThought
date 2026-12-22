//! Preview and approval through the executable, with no tools on PATH.

#[path = "investigation/research.rs"]
mod research;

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

    for flag in [&["--allow-provider", "claude"][..], &["--allow-codex"]] {
        let args = [&submit[..], &["--environment", "unused"], flag].concat();
        assert_eq!(offline(root, &args).status.code(), Some(2));
    }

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
