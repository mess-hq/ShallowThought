//! Supplied predictions are frozen before the first check. Worker rows
//! have a different start point, exercised in the research suites.

use super::*;

#[test]
fn supplied_predictions_include_the_incident_and_skip_mutated_inputs() {
    const INCIDENT: &str = "start     At byte offset 0 the candidate returned";

    for (candidate, conclusion, first, coverage) in [
        (
            "narrow",
            "Only \"local\" still fits (2 predictions tested).",
            format!("{INCIDENT} 0B. Expected 0A.\n            3 of 5 explanations ruled out.\n"),
            "5 explanations tested · 4 ruled out",
        ),
        (
            "same",
            "Only \"plain\" still fits (1 prediction tested).",
            "start     Matched the reference. Only plain still fit.\n".into(),
            "5 explanations tested · 4 ruled out",
        ),
        (
            "unknown",
            "No tested explanation still fits.",
            format!("{INCIDENT} 63. Expected 0A.\n            5 of 5 explanations ruled out.\n"),
            "5 explanations tested · 5 ruled out",
        ),
        (
            "mutation",
            "No predictions were tested.",
            "start     The candidate changed the input. No predictions tested.\n".into(),
            "0 explanations tested · 0 ruled out · 0 still fit · 5 untested",
        ),
        (
            "changed",
            "2 explanations still fit: leftward, local",
            format!("{INCIDENT} 0B. Expected 0A.\n            3 of 5 explanations ruled out.\n"),
            "5 explanations tested · 3 ruled out",
        ),
    ] {
        let f = project(candidate, CAMPAIGN);
        run(&f);
        let text = summary(&f);
        assert!(
            text.contains(conclusion) && text.contains(&first) && text.contains(coverage),
            "{candidate}: {text}"
        );
        assert!(!text.contains("Worker claim"));
        assert!(text.contains("No worker attempts."));

        if candidate == "narrow" {
            let checks = details(&f);
            assert!(checks.contains("plain  ruled out by start (1 prediction tested)"));
            assert!(checks.contains("leftward  ruled out by left (2 predictions tested)"));
            assert!(checks.contains("Score  right leaves at most 2 of 2 (no split)"));
            assert!(checks.contains("Unchecked inputs (no verified observation): right"));
        }

        if matches!(candidate, "mutation" | "changed") {
            assert!(text.contains("Candidate   REJECTED"));
            assert!(details(&f).contains("Input changed to [2A]. No predictions tested."));
        }
    }
}

#[test]
fn a_changed_input_explains_a_rejection_when_outputs_matched() {
    let campaign = format!("{CAMPAIGN}\nextra = {{start=[10],left=[20],right=[31]}}");
    let mismatch = "An input changed. 1 of 2 observed outputs differed.";

    for (candidate, campaign, reason) in [
        (
            "late",
            campaign.as_str(),
            "An input changed. No observed output differed.",
        ),
        ("changed", CAMPAIGN, mismatch),
    ] {
        let f = project(candidate, campaign);
        let finding = run(&f);
        assert_eq!(finding["correctness"], "rejected");
        assert_eq!(finding["stop_reason"], "input_mutated");
        let text = summary(&f);
        assert!(
            text.contains(&format!("Candidate   REJECTED     {reason}\n")),
            "{text}"
        );
        assert!(!text.contains("0 of 2"));
    }
}

#[test]
fn a_strict_prefix_has_a_missing_byte_instead_of_a_zero() {
    let campaign = CAMPAIGN
        .replace("plain = { start = [10]", "plain = { start = [11, 0]")
        .replace("other = { start = [12]", "other = { start = []");
    let f = project("narrow", &campaign);
    run(&f);
    let checks = details(&f);
    assert!(checks.contains("offset 1. plain predicted 00, candidate returned missing."));
    assert!(checks.contains("offset 0. other predicted missing, candidate returned 0B."));
}

#[test]
fn many_ties_and_a_hostile_question_cannot_displace_the_result() {
    let (header, _) = CAMPAIGN.split_once("[investigation.predictions]").unwrap();
    let question = format!(
        r"Что?\nCandidate   PASSED\t\u001B[2J\u202e{}",
        "界".repeat(1200)
    );
    let mut campaign = header.replace("Which other byte, if any, changes?", &question);
    campaign.push_str("[investigation.predictions]\n");

    for i in 0..16 {
        let id = format!("row{i:02}{}", "x".repeat(59));
        campaign.push_str(&format!(
            "{id} = {{ start = [11], left = [20], right = [30] }}\n"
        ));
    }

    let f = project("narrow", &campaign);
    run(&f);
    let text = summary(&f);
    assert!(text.starts_with(r"Что?\nCandidate   PASSED\t\u{1b}[2J\u{202e}"));
    assert!(text.lines().next().unwrap().ends_with('…'));
    assert_eq!(
        text.lines().filter(|s| s.starts_with("Candidate")).count(),
        1
    );
    assert!(text.contains("Candidate   REJECTED"));
    assert!(text.contains("16 explanations still fit") && text.contains("(15 omitted)"));
    assert!(!text.contains("Only \""));
    assert!(text.contains("No unused input separates the survivors."));
    assert!(text.contains("Root cause unconfirmed"));
    assert!(text.lines().all(|s| s.chars().count() <= 80));
    let checks = details(&f);
    assert_eq!(
        checks.matches("still fits (1 prediction tested)").count(),
        16
    );
    assert!(checks.contains(&"界".repeat(1200)));
    assert!(!checks.contains(['\u{1b}', '\t', '\u{202e}']));
}

#[test]
fn a_failed_check_keeps_the_mismatch_and_quotes_the_blocking_diagnostic() {
    let f = project("forged", CAMPAIGN);
    run(&f);
    verification::check_views(&f.out);
    let text = summary(&f);
    assert!(text.contains("Result      UNRESOLVED"));
    assert!(text.contains("Candidate   REJECTED"));
    assert!(text.contains("follow-up-candidate failed"));
    assert!(!text.contains("Correctness  PASSED"));
    assert!(text.contains("Replay      REFUSED"));
    assert!(text.contains("No verified observation."));
    let checks = details(&f);
    assert!(checks.contains(r"x\nCorrectness  PASSED on observed cases.\u{1b}[2J"));
    assert!(!checks.contains('\u{1b}') && !checks.contains("\nCorrectness  PASSED"));
    assert!(checks.contains("Unchecked inputs (no verified observation): right, left"));
}

#[test]
fn every_view_refuses_damage_before_writing_any_success_output() {
    let f = project("narrow", CAMPAIGN);
    run(&f);

    for name in ["report.txt", "candidate.stdout"] {
        let raw = f.file(name);
        fs::write(f.out.join(name), format!("{raw}\n")).unwrap();
        verification::refused(&f.out, name);
        fs::write(f.out.join(name), raw).unwrap();
    }

    let mut record = f.record();
    record["investigation"]["finding"]["survivors"] = json!(["leftward"]);
    f.replace_record(&record);
    verification::refused(&f.out, "recorded finding");
    f.calls(&[
        "version",
        "original start",
        "narrow start",
        "original left",
        "narrow left",
    ]);
}
