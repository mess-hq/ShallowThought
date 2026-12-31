//! Crash on either side of the conditional reviewer's durable intent.

use serde_json::{Value, json};

use super::*;
use crate::experiment::desktop::Phase;

// A brief-only request gets a valid design on the first call. Reuse the
// pinned proposal shape without claiming any project observations.
fn candidate() -> Fixture {
    let f = setup();
    let root = f.root.path();
    fs::remove_file(root.join("project/question.md")).unwrap();
    let record: Value = serde_json::from_str(fixture::PROPOSAL).unwrap();
    let raw = record["attempts"].as_array().unwrap().last().unwrap()["completion"]["message"]["Ok"]
        .as_str()
        .unwrap();
    let mut plan: Value = serde_json::from_str(raw).unwrap();
    plan["answer"]["observations"] = json!([]);
    let reply = json!({
        "type": "item.completed",
        "item": {"id":"one","type":"agent_message","text":plan.to_string()}
    });
    assert!(!reply.to_string().contains('\''));
    let script = format!(
        r#"#!/bin/sh
set -eu
printf 'called\n' >> "$PATH/calls"
printf '%s\n' '{{"type":"thread.started","thread_id":"offline"}}' '{{"type":"turn.started"}}'
printf '%s\n' '{reply}'
printf '%s\n' '{{"type":"turn.completed","usage":{{"input_tokens":11,"output_tokens":7}}}}'
"#
    );
    fs::write(root.join("planner"), script).unwrap();
    f
}

#[test]
fn an_unreadable_marker_does_not_end_observation_of_a_live_continuation() {
    let f = candidate();
    let mut owner = f.serve("methodology-candidate,methodology-intent");
    submit(&f, "Planning started");
    owner.checkpoint("methodology-candidate");
    let home = f.root.path().join(".tho");
    let draft = latest(&f);
    let saved = || History::load(&home, &draft, None).unwrap().unwrap();
    let marker = home.join("daemon.identity");
    let held = home.join("temporarily-unavailable");
    fs::rename(&marker, &held).unwrap();
    let waiting = saved().reading().unwrap();
    fs::rename(&held, &marker).unwrap();

    owner.release();
    owner.checkpoint("methodology-intent");
    let admitted = saved().reading().unwrap();
    owner.crash();
    let lost = saved().reading().unwrap();
    assert_eq!(admitted.id, waiting.id);
    assert_eq!(admitted.phase, Phase::Reviewing);
    assert_eq!(lost.id, waiting.id);
    assert_eq!(lost.phase, Phase::Uncertain);
    assert!(lost.plan.is_some());
    f.calls(&["called"]);
    assert_eq!(waiting.phase, Phase::PlanSaved);
}

#[test]
fn an_intent_accepted_before_expiry_can_commit_after_the_deadline() {
    let f = candidate();
    let seconds = 5;
    f.configure(&format!("max_elapsed_seconds = {seconds}\n{OPERATOR}"));
    let mut owner = f.serve("methodology-before-commit,methodology-intent");
    submit(&f, "Planning started");
    owner.checkpoint("methodology-before-commit");
    let home = f.root.path().join(".tho");
    let draft = latest(&f);
    let saved = || History::load(&home, &draft, None).unwrap().unwrap();

    // The worker has captured accepted_ms and cannot commit until released.
    // Wait out the entire budget so even the latest possible deadline passed.
    std::thread::sleep(Duration::from_secs(seconds));
    let waiting = saved().reading().unwrap();
    owner.release();
    owner.checkpoint("methodology-intent");
    owner.crash();
    let lost = saved().reading().unwrap();
    assert_eq!(lost.id, waiting.id);
    assert_eq!(lost.phase, Phase::Uncertain);
    assert!(lost.plan.is_some());
    f.calls(&["called"]);
    assert_eq!(waiting.phase, Phase::PlanSaved);
}

#[test]
fn expiry_before_review_admission_waits_for_the_saved_skip_reason() {
    let f = candidate();
    let seconds = 5;
    f.configure(&format!("max_elapsed_seconds = {seconds}\n{OPERATOR}"));
    let mut owner = f.serve("methodology-candidate");
    submit(&f, "Planning started");
    owner.checkpoint("methodology-candidate");
    let home = f.root.path().join(".tho");
    let draft = latest(&f);
    let saved = || History::load(&home, &draft, None).unwrap().unwrap();

    // The same expiry before acceptance must produce a skip, never an intent.
    std::thread::sleep(Duration::from_secs(seconds));
    let waiting = saved().reading().unwrap();
    assert_eq!(waiting.phase, Phase::PlanSaved);
    owner.release();
    let until = Instant::now() + Duration::from_secs(10);

    loop {
        let current = saved().reading().unwrap();
        assert_eq!(current.id, waiting.id);
        assert!(current.plan.is_some());

        if current.phase == Phase::ReviewMissing {
            assert!(current.detail.contains("ran out of time before review"));
            break;
        }

        assert_eq!(current.phase, Phase::PlanSaved);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }

    owner.stop(&f);
    f.calls(&["called"]);
}

#[test]
fn review_progress_belongs_to_the_same_snapshot_as_the_saved_plan() {
    let f = candidate();
    let mut owner = f.serve("methodology-candidate,methodology-intent");
    submit(&f, "Planning started");
    owner.checkpoint("methodology-candidate");
    let home = f.root.path().join(".tho");
    let draft = latest(&f);
    let saved = || History::load(&home, &draft, None).unwrap().unwrap();
    let before = saved();

    owner.release();
    owner.checkpoint("methodology-intent");
    owner.crash();

    // Rendering a delayed snapshot must still ask for another observation.
    let previous = before.reading().unwrap();
    assert_eq!(previous.phase, Phase::PlanSaved);
    let current = saved().reading().unwrap();
    assert_eq!(current.id, previous.id);
    assert_eq!(current.phase, Phase::Uncertain);
    assert!(current.plan.is_some());
    f.calls(&["called"]);
}

#[test]
fn no_automatic_review_after_owner_loss_on_either_side_of_intent() {
    for (point, held) in [
        ("methodology-candidate", false),
        ("methodology-intent", true),
    ] {
        let f = candidate();
        let mut owner = f.serve(point);
        submit(&f, "Planning started");
        owner.checkpoint(point);
        let home = f.root.path().join(".tho");
        let draft = latest(&f);
        let saved = || History::load(&home, &draft, None).unwrap().unwrap();

        let (active, stopped) = if held {
            (Phase::Reviewing, Phase::Uncertain)
        } else {
            (Phase::PlanSaved, Phase::ReviewMissing)
        };

        assert_eq!(saved().reading().unwrap().phase, active);
        owner.crash();

        let check = || {
            let history = saved();
            let page = history.reading().unwrap();
            assert_eq!(page.phase, stopped);
            assert!(page.plan.is_some());
            let review = history.review.unwrap();
            assert!(review.confirm(Choice::Approve, false).is_err());
            assert!(review.handoff().is_err());
            assert!(review.show_plan(None).contains("Should we reorder?"));
            assert_eq!(review.unsettled().is_some(), held);
            assert_eq!(review.method(None).contains("Do not retry"), held);
            f.calls(&["called"]);
        };

        check();
        let mut successor = f.serve("");
        check();

        if held {
            account(&f, &draft, true, "Accounting recorded");
        }

        assert!(history(&f).contains("Use request"));
        successor.stop(&f);
        f.calls(&["called"]);
    }
}

#[test]
fn an_independent_registered_adapter_reviews_without_a_planning_branch() {
    let f = candidate();
    let root = f.root.path();
    f.configure(&format!(
        r#"{OPERATOR}
[providers.echo]
executable = "fixture-echo"
cli_version = "1.0.0"
[agents.third]
provider = "echo"
model = "fixture"
[roles]
methodology_reviewer = "third"
"#
    ));
    let echo = root.join("fixture-echo");
    let assessment = json!({"version":1, "answer":{
        "kind":"assessment", "outcome":"supported", "decision":"Should we reorder?",
        "conclusion":"Compare orders.", "limits":"One group of readers.",
        "alternative":"Prior familiarity.", "decision_test":"No difference in order.",
        "question":"", "findings":[]
    }});
    let command = format!(
        r#"#!/bin/sh
set -eu
IFS= read -r request || test -n "$request"
case "$request" in
    *'"role":"methodology"'*) ;;
    *) exit 2 ;;
esac
printf 'third\n' >> "$PATH/calls"
printf '%s' '{assessment}'
"#
    );
    double(&echo, command);
    let mut owner = f.serve("");
    submit(&f, "Planning started");
    let home = root.join(".tho");
    let draft = latest(&f);
    let until = Instant::now() + Duration::from_secs(10);

    loop {
        let history = History::load(&home, &draft, None).unwrap().unwrap();

        if let Some(review) = history.review
            && review.confirm(Choice::Approve, false).is_ok()
        {
            assert!(review.history().contains("third · Echo · fixture"));
            assert!(review.handoff().is_err());
            break;
        }

        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }

    owner.stop(&f);
    f.calls(&["called", "third"]);
}
