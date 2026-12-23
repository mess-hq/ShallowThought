//! Choosing agents and reading a preview are local. Nothing here has an
//! owner, so any request that left the session would report one missing.

use super::*;
use crate::experiment::planning::{fixture, review::Review};

const AGENTS: &str = r#"
[agents.first]
provider = "codex"
model = "model-a"
cost = "low"
description = "Quick checks."
[agents.second]
provider = "codex"
model = "model-b"
"#;

fn reviewed(settings: &str) -> (Lab, String) {
    let lab = Lab::new();
    let home = lab.path("home");
    let id = fixture::reviewed(&home).1;
    let program = home.join("offline");
    fs::write(
        home.join("environment.toml"),
        format!(
            "version = 1\n[providers.codex]\nexecutable = {:?}\ncli_version = \"0.179.0\"\nsandbox = \"read-only\"\n{AGENTS}{settings}",
            program.to_str().unwrap()
        ),
    )
    .unwrap();
    (lab, id)
}

fn untouched(lab: &Lab, id: &str) {
    let review = Review::load(&lab.path("home"), id).unwrap();
    assert!(review.perspectives(1).contains("No such perspectives"));
    assert!(review.unsettled().is_none());
    assert!(lab.runs.calls.borrow().is_empty());
}

#[test]
fn a_plan_without_a_pool_explains_how_to_add_one() {
    let (lab, id) = reviewed("");
    let text = lab.type_in(&[&id, "perspectives", "Which order?", "q"]);
    assert!(text.contains("Add [pools.NAME]"), "{text}");
    assert!(!text.contains("to authorize"));
    untouched(&lab, &id);
}

#[test]
fn a_refused_group_is_asked_again_and_a_blank_line_cancels() {
    let (lab, id) = reviewed("[pools.pair]\nagents = [\"second\", \"first\"]\n");
    let text = lab.type_in(&[
        &id,
        "perspectives",
        "",
        "perspectives",
        "Which order?",
        "3",
        "second second",
        "",
        "q",
    ]);

    for part in [
        "Research pool · pair · up to 1 at once",
        "[1] second  Codex · model-b · cost unknown",
        "[2] first   Codex · model-a · cost low\n    Quick checks.",
        "\"3\" is not in this pool",
        "second is listed twice",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }

    assert_eq!(text.matches("Cancelled. No request sent.").count(), 2);
    assert!(!text.contains("to authorize"));
    untouched(&lab, &id);
}
