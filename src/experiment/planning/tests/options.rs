//! Two profiles for one Claude model that differ only in requested effort.

use super::*;
use crate::experiment::{
    definition::agents::{DraftSettings, Role as Seat},
    worker::Launch,
};

const TWO: &str = r#"
version = 1
max_elapsed_seconds = 12
[providers.claude]
executable = "offline"
cli_version = "2.1.353"
[agents.quick]
provider = "claude"
model = "claude-sonnet-4-6"
options = { effort = "low" }
[agents.careful]
provider = "claude"
model = "claude-sonnet-4-6"
options = { effort = "high" }
[roles]
planner = "quick"
methodology_reviewer = "careful"
"#;

fn lab() -> Lab {
    let lab = Lab::new();
    fs::write(lab.home.join("environment.toml"), TWO).unwrap();
    lab
}

fn launch(lab: &Lab, effort: Option<&str>) -> Launch {
    let mut claude = json!({
        "executable": lab.home.join("offline"),
        "cli_version": "2.1.353",
        "model": "claude-sonnet-4-6"
    });

    if let Some(effort) = effort {
        claude["effort"] = json!(effort);
    }

    serde_json::from_value(json!({
        "grant": "claude",
        "operator": {"claude": claude},
        "ceiling": 12,
        "login": {"home": lab.home, "config": null}
    }))
    .unwrap()
}

fn request(lab: &Lab) -> Submission {
    let launches = Launches {
        primary: Box::new(launch(lab, Some("low"))),
        reviewer: Some(Box::new(launch(lab, Some("high")))),
    };
    Preview::freeze(
        &lab.draft,
        &lab.home,
        true,
        launches,
        lab.home.clone().into_os_string(),
    )
    .unwrap()
    .grant()
    .unwrap()
}

/// The digest that an honest preview would bind for this launch.
fn rebound(lab: &Lab, seat: Seat, launch: &Launch) -> String {
    let db = journal::open(&lab.home).unwrap();
    let preview = DraftSettings::load(&lab.home, &db, &lab.draft.id).unwrap();
    let path = lab.home.as_os_str();
    let (_, _, executable) = preview.preferences.operator(seat, path).unwrap();
    hash(&(
        launch,
        executable,
        path.as_encoded_bytes(),
        preview.revision(),
        &preview.preferences.selected,
    ))
    .unwrap()
}

/// Repair every digest after swapping the launch, so nothing but the typed
/// comparison with the configured profile can refuse it.
#[test]
fn a_launch_with_another_effort_is_refused_even_with_every_digest_rebound() {
    let lab = lab();

    for (planner, reviewer, admitted) in [
        (Some("high"), Some("high"), false),
        (None, Some("high"), false),
        (Some("low"), Some("low"), false),
        (Some("low"), None, false),
        (Some("high"), Some("low"), false),
        (Some("low"), Some("high"), true),
    ] {
        let mut job = request(&lab);
        let [first, second] = [planner, reviewer].map(|effort| launch(&lab, effort));
        job.inputs.launch_sha256 = rebound(&lab, Seat::Planner, &first);
        let bound = job.inputs.reviewer.as_mut().unwrap();
        bound.launch_sha256 = rebound(&lab, Seat::Reviewer, &second);
        *job.launch.primary = first;
        job.launch.reviewer = Some(Box::new(second));
        job.grant.inputs_sha256 = hash(&job.inputs).unwrap();

        let outcome = lab.admit(&job).map(drop).map_err(|e| e.to_string());
        assert_eq!(outcome.is_ok(), admitted, "{planner:?} {reviewer:?}");
        assert_eq!(lab.history().unwrap().is_some(), admitted);

        if let Err(reason) = outcome {
            assert!(reason.contains("Request a fresh preview"), "{reason}");
        }
    }

    let saved = lab.history().unwrap().unwrap();
    let shown = saved.details(&lab.draft);

    for line in [
        "Planner               quick · Claude Code · claude-sonnet-4-6 · requested effort low\n",
        "Methodology reviewer  careful · Claude Code · claude-sonnet-4-6 · requested effort high\n",
    ] {
        assert!(shown.contains(line), "{line}\n{shown}");
    }
}

/// History reads the record it has, whatever the settings say later.
#[test]
fn changing_only_the_effort_retires_a_preview_and_leaves_history_alone() {
    let lab = lab();
    let job = request(&lab);
    let file = lab.home.join("environment.toml");

    for other in [
        TWO.replace("\"low\"", "\"medium\""),
        TWO.replace("\"high\"", "\"max\""),
        TWO.replace("options = { effort = \"low\" }\n", ""),
    ] {
        fs::write(&file, other).unwrap();
        let reason = lab.admit(&job).err().unwrap().to_string();
        assert!(reason.contains("Request a fresh preview"), "{reason}");
        assert!(lab.history().unwrap().is_none());
    }

    fs::write(&file, TWO).unwrap();
    lab.admit(&job).unwrap();
    let before = lab.history().unwrap().unwrap().details(&lab.draft);
    fs::write(&file, TWO.replace("\"low\"", "\"max\"")).unwrap();
    assert_eq!(lab.history().unwrap().unwrap().details(&lab.draft), before);
    assert!(before.contains("requested effort low") && !before.contains("effort max"));
}
