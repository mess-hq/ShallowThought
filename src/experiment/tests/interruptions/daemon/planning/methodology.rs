//! Crash on either side of the conditional reviewer's durable intent.

use serde_json::{Value, json};

use super::*;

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
fn no_automatic_review_after_owner_loss_on_either_side_of_intent() {
    for (point, held) in [
        ("methodology-candidate", false),
        ("methodology-intent", true),
    ] {
        let f = candidate();
        let mut owner = f.serve(point);
        submit(&f, "Planning started");
        owner.checkpoint(point);
        owner.crash();
        let home = f.root.path().join(".tho");
        let draft = latest(&f);

        let check = || {
            let history = History::load(&home, &draft, None).unwrap().unwrap();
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
