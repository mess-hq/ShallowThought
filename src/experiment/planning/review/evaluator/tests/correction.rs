//! Correcting code neither edits a plan nor transfers an assignment.

use super::*;
use crate::experiment::reviewed_controls::catalog;

fn revise(lab: &Lab, message: &str) -> Result<Preview, Error> {
    Preview::freeze_author(
        &lab.read(),
        &lab.home,
        Launches::fixture(lab.launch(), NEED),
        lab.home.clone().into(),
        Some(message),
    )
}

#[test]
fn correction_reconstructs_the_same_disclosure_but_never_inherits_checks() {
    let lab = binding::reversal();
    assert!(revise(&lab, "No parent").is_err());
    run(&lab, reply(&draft()));
    fs::write(lab.home.join(catalog::FILE), catalog::fixture()).unwrap();
    lab.read().assign_checks(&lab.home).unwrap();
    let parent = lab.read();
    let previous = parent.applicability(None).assigned().unwrap().id.clone();
    let text = "Check all mirrored positions.";
    let proposed = revise(&lab, text).unwrap();
    assert!(proposed.summary().contains("full source of draft 1"));
    let disclosed = json!(proposed.request);
    assert_eq!(disclosed["amendment"]["source"], SOURCE);
    assert_eq!(disclosed["amendment"]["correction"]["instruction"], text);
    assert_eq!(disclosed["plan"], json!(parent.latest().plan));
    assert!(disclosed.get("cases").is_none());
    let grant = proposed.grant().unwrap();
    let mut changed = revise(&lab, text).unwrap().grant().unwrap();
    changed.inputs.correction.as_mut().unwrap().number = 3;
    changed.grant = changed.inputs.grant(&changed.basis).unwrap();
    assert!(admit(&lab, &changed).is_err());
    let (mut journal, request) = admit(&lab, &grant).unwrap();
    assert_eq!(json!(request), disclosed);
    assert!(lab.read().applicability(None).assigned().is_err());
    begin(&mut journal);
    settle(&mut journal, &request, reply(&draft()));
    assert!(admit(&lab, &grant).is_err());
    let current = lab.read();
    assert_eq!(current.correction_parent().unwrap(), 2);
    assert_eq!(
        json!(
            current
                .preparation(None)
                .unwrap()
                .rebuild(&current)
                .unwrap()
        ),
        disclosed
    );
    assert!(current.applicability(None).assigned().is_err());
    assert!(current.applicability(Some(1)).assigned().is_err());
    assert!(current.evaluator(Some(1), Part::Source).contains("check()"));
    current.assign_checks(&lab.home).unwrap();
    assert_ne!(
        previous,
        lab.read().applicability(None).assigned().unwrap().id
    );
}

#[test]
fn failed_correction_is_charged_and_retry_needs_a_new_code_and_a_live_parent() {
    let lab = approved();
    run(&lab, reply(&draft()));

    for bad in ["", "   ", "\x1b", &"x".repeat(4097)] {
        assert!(revise(&lab, bad).is_err());
    }

    let grant = revise(&lab, "Try again.").unwrap().grant().unwrap();
    let (mut journal, request) = admit(&lab, &grant).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, failed());
    assert!(admit(&lab, &grant).is_err());

    for part in [Part::Summary, Part::Checks] {
        let shown = lab.read().evaluator(None, part);
        assert!(shown.contains("evaluator 1 source"), "{shown}");
        assert!(shown.contains("evaluator correct") && shown.contains("fresh code"));
        assert!(!shown.contains("Use evaluator to read it"));
    }

    let later = revise(&lab, "Only revise the check.")
        .unwrap()
        .grant()
        .unwrap();
    assert_ne!(grant.id(), later.id());
    assert_eq!(later.inputs.correction.as_ref().unwrap().number, 1);
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    assert!(admit(&lab, &later).is_err());
    assert!(revise(&lab, "Old approval").is_err());
    assert!(lab.read().check_prepare().is_ok());
    assert!(
        lab.read()
            .evaluator(Some(2), Part::History)
            .contains("Try again.")
    );
}

#[test]
fn late_correction_stays_readable_but_only_its_counted_parent_can_be_revised() {
    let lab = approved();
    run(&lab, reply(&draft()));
    let grant = revise(&lab, "Correct the counted program.")
        .unwrap()
        .grant()
        .unwrap();
    let (mut journal, request) = admit(&lab, &grant).unwrap();
    begin(&mut journal);
    journal.update(|record, _, _| record.cancel()).unwrap();
    settle(&mut journal, &request, reply(&draft()));
    assert!(admit(&lab, &grant).is_err());
    let review = lab.read();
    assert!(review.prepared());
    assert_eq!(review.failed_correction_parent(), Some(1));
    assert!(
        review
            .evaluator(Some(2), Part::Source)
            .contains(SOURCE.lines().next().unwrap())
    );

    for part in [Part::Summary, Part::Checks] {
        let shown = review.evaluator(None, part);
        assert!(
            shown.contains("it arrived after its call was stopped"),
            "{shown}"
        );
        assert!(shown.contains("evaluator 1 source"), "{shown}");
        assert!(shown.contains("evaluator correct") && shown.contains("fresh code"));
    }

    let fresh = revise(&lab, "Start from the eligible parent.")
        .unwrap()
        .grant()
        .unwrap();
    assert_ne!(fresh.id(), grant.id());
    assert_eq!(fresh.inputs.correction.unwrap().number, 1);
}

#[test]
fn both_consent_views_preserve_literal_escapes_combining_marks_and_newlines() {
    let comment = "//\tcafe\u{301} and cafe\\u{301}";

    for ending in ["", "\n"] {
        let text = format!("package main\n{comment}{ending}");
        let shown = render::numbered_program(&text);
        assert!(shown.contains(&format!("  2 │ {comment}")));
        assert_eq!(shown.ends_with("[no final newline]"), ending.is_empty());
    }
}
