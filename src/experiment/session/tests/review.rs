//! Feed the exact would-be confirmation while the preview is still
//! queued. A PTY alone cannot reliably force this point in the exchange.

use super::*;
use crate::experiment::{bundle::digest, planning::review::Review};

fn original(lab: &Lab) -> String {
    let raw = include_bytes!("../../planning/tests/v1/proposal.json").trim_ascii_end();
    let record: serde_json::Value = serde_json::from_slice(raw).unwrap();
    let i = &record["inputs"];
    let brief = Brief::recorded(i["brief"].as_str().unwrap()).unwrap();
    let local = Local {
        directory: None,
        greeting: "hello",
    };
    lab.drafts().create(&brief, &Origin::Typed, &local).unwrap();
    let db = lab.drafts().history().unwrap().unwrap();
    db.execute(
        "UPDATE drafts SET id=?,directory=?,directory_id=?",
        rusqlite::params![
            i["draft_id"].as_str(),
            i["directory"].as_str(),
            i["directory_id"].as_str()
        ],
    )
    .unwrap();
    let id = i["id"].as_str().unwrap();
    db.execute(
        "INSERT INTO proposals(id,draft,number,held,sha256,body) VALUES(?,?,1,0,?,?)",
        (id, i["draft_id"].as_str(), digest(raw), raw),
    )
    .unwrap();
    id.into()
}

#[test]
fn a_queued_correct_code_a_late_yes_and_a_reused_code_approve_nothing() {
    let lab = Lab::new();
    let id = original(&lab);
    let view = || Review::load(&lab.path("home"), &id).unwrap();
    let text = lab.type_in(&[
        &id,
        "help",
        "approve\n4824821",
        "y",
        "approve",
        "4824821",
        "q",
    ]);
    assert!(text.contains("Only ask and change can send text"));
    assert!(text.contains(EARLY));
    assert!(text.contains("Type 4824821 to confirm"));
    assert!(text.contains("Type 4824822 to confirm"));
    assert_eq!(
        text.matches("Cancelled. No request sent or decision made.")
            .count(),
        2
    );
    assert!(view().handoff().is_err());

    let receipt = lab.type_in(&[&id, "approve", "4824821", "q"]);
    assert!(receipt.contains("Plan v1 · approved"));
    let approved = view();
    let handoff = approved.handoff().unwrap();
    assert_eq!(handoff.revision.plan.permissions, "Ask participants.");
    assert!(!handoff.evaluator_review_required);
    let text = lab.type_in(&[&id, "withdraw\n4824821", "", "q"]);
    assert!(text.contains(EARLY));
    assert_eq!(view().handoff().unwrap().decision.id, handoff.decision.id);
    assert!(lab.runs.calls.borrow().is_empty());
}

#[test]
fn interruption_before_accepting_the_right_code_creates_no_decision() {
    let lab = Lab::new();
    let id = original(&lab);
    let cancel = AtomicBool::new(false);
    let mut moves = typed(&[&id, "approve"]);
    moves.push(Move::Meanwhile(Box::new(|| {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed)
    })));
    moves.extend(typed(&["4824821"]));
    let input = Input::new(Script(moves.into()));
    let mut out = Vec::new();
    Session::new(input, &mut out, &lab.runs, lab.setting(0), &cancel)
        .run(None)
        .unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("Type 4824821 to confirm")
    );
    assert!(
        Review::load(&lab.path("home"), &id)
            .unwrap()
            .handoff()
            .is_err()
    );
}

#[test]
fn bad_proposal_ids_return_to_the_prompt_without_creating_another_question() {
    let lab = Lab::new();
    let id = original(&lab);
    let missing = format!("proposal-{}", "f".repeat(32));
    let text = lab.type_in(&["proposal-abc", &missing, &id, "back", "q"]);
    assert!(text.contains("not a complete ID"));
    assert!(text.contains("Cannot open proposal"));
    assert!(text.contains("Plan v1 · awaiting review"));
    assert!(text.contains("Back to draft"));
    assert_eq!(lab.only().brief.question(), "Why?");
}
