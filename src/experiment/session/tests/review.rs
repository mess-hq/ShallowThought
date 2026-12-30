//! Feed the exact would-be confirmation while the preview is still
//! queued. A PTY alone cannot reliably force this point in the exchange.

use super::*;
use crate::experiment::planning::{fixture, review::Review};

/// Use the same input, discard, inspection and fresh-code path as review.
/// The simulation has no command, dispatcher or service request.
pub(in crate::experiment) fn scripted_consent(
    home: &std::path::Path,
    summary: &str,
    details: &str,
    lines: &[&str],
    cancel: &AtomicBool,
    waiting: impl FnOnce(),
) -> (bool, String) {
    let lab = Lab::new();
    let mut setting = lab.setting(0);
    setting.home = home.into();
    let mut moves = vec![Move::Meanwhile(Box::new(waiting))];
    moves.extend(typed(lines));
    let input = Input::new(Script(moves.into()));
    let mut out = Vec::new();
    let mut terminal = Session::new(input, &mut out, &lab.runs, setting, cancel);

    let confirmed = match terminal.accept_terms(summary, details, "allow this simulation once") {
        Ok(answer) => answer,
        Err(Leave::Quit) => false,
        Err(_) => panic!("unexpected terminal failure"),
    };

    assert!(lab.runs.calls.borrow().is_empty());
    (confirmed, String::from_utf8(out).unwrap())
}

pub(in crate::experiment) fn scripted_qualification(
    home: &std::path::Path,
    preview: crate::experiment::planning::review::evaluator::qualification::Preview,
    lines: &[&str],
) -> (
    Option<crate::experiment::planning::review::evaluator::qualification::Confirmation>,
    String,
) {
    let lab = Lab::new();
    let mut setting = lab.setting(0);
    setting.home = home.into();
    let input = Input::new(Script(typed(lines).into()));
    let mut out = Vec::new();
    let cancel = AtomicBool::new(false);
    let mut terminal = Session::new(input, &mut out, &lab.runs, setting, &cancel);

    let confirmed = match terminal.confirm_qualification(preview) {
        Ok(receipt) => receipt,
        Err(Leave::Quit) => None,
        Err(_) => panic!("unexpected terminal failure"),
    };

    assert!(lab.runs.calls.borrow().is_empty());
    (confirmed, String::from_utf8(out).unwrap())
}

pub(in crate::experiment) fn scripted_blocked(
    home: &std::path::Path,
    review: &Review,
) -> [String; 2] {
    let lab = Lab::new();
    let mut setting = lab.setting(0);
    setting.home = home.into();
    let input = Input::new(Script(typed(&[]).into()));
    let mut out = Vec::new();
    let cancel = AtomicBool::new(false);
    let mut terminal = Session::new(input, &mut out, &lab.runs, setting, &cancel);
    let (Ok(run), Ok(qualify)) = (terminal.experiment(review), terminal.qualify(review)) else {
        panic!("a blocked preview must not ask for confirmation");
    };

    assert!(lab.runs.calls.borrow().is_empty() && out.is_empty());
    [run, qualify]
}

fn original(lab: &Lab) -> String {
    fixture::reviewed(&lab.path("home")).1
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
    assert!(text.contains(
        "Only ask, change, request, perspectives, prepare, evaluator correct and validate checks can send text to agents."
    ));
    assert!(text.contains("validate checks  Check duplicate claims locally"));
    assert!(text.contains("evaluator [N] validation  Private answers"));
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
    assert!(text.contains("Plan v1 · Methodology reviewed"));
    assert!(text.contains("Back to draft"));
    assert_eq!(lab.only().brief.question(), "Why?");
}

#[test]
fn an_edit_names_the_approval_and_retires_it_only_with_its_own_code() {
    let lab = Lab::new();
    let id = original(&lab);
    let view = || Review::load(&lab.path("home"), &id).unwrap();
    lab.type_in(&[&id, "approve", "4824821", "q"]);
    let decision = view().handoff().unwrap().decision.id.clone();
    let saved = lab.only();

    let kept = lab.type_in(&[&id, "back", "r", "", "q"]);
    assert!(kept.contains(&format!("retires approval {decision} of plan v1")));
    assert!(kept.contains("Type 4824821 to save the edit and retire this approval"));
    assert!(kept.contains("Nothing changed. Approval kept"));
    assert_eq!(lab.only(), saved);

    // New words are discarded with a wrong reply, an old code or a yes.
    for reply in ["y", "4824820", "4824822"] {
        let text = lab.type_in(&[&id, "back", "e", "Why now?", reply, "q"]);
        assert!(text.contains("Nothing changed. Approval kept"), "{reply}");
        assert_eq!(lab.only(), saved, "{reply}");
    }

    assert_eq!(view().handoff().unwrap().decision.id, decision);

    let retired = lab.type_in(&[&id, "back", "r", "4824821", "q"]);
    assert!(retired.contains("Draft saved locally"));
    assert_eq!(lab.only().revision, saved.revision + 1);
    assert!(!view().current() && view().handoff().is_err());
    assert!(lab.runs.calls.borrow().is_empty());
}

#[test]
fn an_edit_without_an_approval_saves_without_a_second_prompt() {
    let lab = Lab::new();
    let id = original(&lab);
    let text = lab.type_in(&[&id, "back", "r", "q"]);
    assert!(!text.contains("retires approval"));
    assert!(!text.contains("to save the edit"));
    assert_eq!(lab.only().revision, 2);
}
