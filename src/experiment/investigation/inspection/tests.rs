//! Names, outcomes and failures at their extremes, without running a bundle.
//! The interruption suites check the same limits on real evidence.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::*;
use crate::experiment::evaluate::Verdict;

const STEPS: [(&str, &str); 4] = [
    ("baseline", "candidate"),
    ("follow-up-baseline", "follow-up-candidate"),
    ("challenge-baseline", "challenge-candidate"),
    ("reopen-baseline", "reopen-candidate"),
];

// The rule for IDs allows 64 characters. Keep the difference at the end.
fn id(length: usize, index: usize) -> String {
    let suffix = format!("{index:02}");
    format!("{}{suffix}", "n".repeat(length - suffix.len()))
}

fn observation(index: usize, probe: &str, matched: bool) -> Value {
    let (baseline, candidate) = STEPS[index];
    json!({
        "probe": probe, "input": [index], "after": [index],
        "expected": [1], "actual": [u8::from(matched)],
        "baseline": baseline, "candidate": candidate
    })
}

fn finding(probes: &[String], matched: bool) -> Value {
    let observations: Vec<_> = probes
        .iter()
        .enumerate()
        .map(|(i, probe)| observation(i, probe, matched))
        .collect();
    json!({
        "question": "Q".repeat(4096), "first": probes[0], "rule": "minimax-v1", "scope": "",
        "observations": observations, "survivors": [], "contradicted_by": {},
        "largest_groups": {}, "unchecked": [], "selection": null, "stop_reason": null,
        "correctness": "rejected"
    })
}

fn selection(probe: &str, ids: &[String]) -> Value {
    let predictions: BTreeMap<_, _> = ids.iter().map(|id| (id, [0])).collect();
    json!({
        "parent": "start", "parent_observation_sha256": "", "probe": probe, "input": [1],
        "predictions": predictions
    })
}

fn choice(stage: &str, probe: &str, ids: &[String]) -> Value {
    let claim = "C".repeat(1024);
    let explanations: Vec<_> = ids
        .iter()
        .map(|id| json!({"id": id, "explanation": claim, "predictions": []}))
        .collect();
    json!({
        "stage": stage, "response_id": "", "incumbent": null,
        "proposal": {"abstention": "", "explanations": explanations},
        "largest_groups": {}, "selection": selection(probe, ids)
    })
}

fn completion(disposition: Value, usage: Option<Value>) -> Completion {
    serde_json::from_value(json!({
        "elapsed_ms": 299_999, "finished_unix_ms": 0, "status": {"exit": 0},
        "observation": {"usage": usage}, "disposition": disposition, "response_id": ""
    }))
    .unwrap()
}

fn settled(stage: Stage, done: &Completion) -> Settled<'_> {
    Settled { stage, done }
}

fn read(value: Value) -> Finding {
    serde_json::from_value(value).unwrap()
}

fn render(value: Value, failure: Option<&Failure>, attempts: &[Settled<'_>]) -> Vec<String> {
    let finding = read(value);
    let lines = summary::lines(
        &History::new(&finding, None),
        Verdict::Unresolved,
        failure,
        attempts,
        None,
        None,
    );

    // The caller still has to add the hint.
    assert!(lines.len() < HEIGHT, "{lines:#?}");

    for line in &lines {
        assert!(!line.contains('\n'), "{line}");
        assert!(line.chars().count() <= WIDTH, "{line}");
    }

    lines
}

fn timeline(lines: &[String]) -> &[String] {
    let start = lines
        .iter()
        .position(|line| line == "What changed the answer")
        .unwrap();
    let rest = &lines[start + 1..];
    let end = rest.iter().position(String::is_empty).unwrap();
    &rest[..end]
}

// Which form of the sentence a check ended with.
fn wording(line: &str) -> &'static str {
    [
        "The candidate matched the reference and ruled out ",
        "Matched the reference, ruling out ",
        "Matched the reference. Only ",
        " One still fit.",
        " survived the test of ",
        " explanations ruled out.",
        ". Only ",
    ]
    .into_iter()
    .find(|words| line.contains(words))
    .unwrap_or_else(|| panic!("{line}"))
}

// The last line of a check that ruled out the first few of these IDs.
fn ending(probes: &[String], ids: &[String], ruled_out: usize, matched: bool) -> &'static str {
    let (gone, left) = ids.split_at(ruled_out);
    let gone: BTreeMap<_, _> = gone.iter().map(|id| (id, &probes[1])).collect();
    let mut value = finding(probes, matched);
    value["selection"] = selection(&probes[1], ids);
    value["contradicted_by"] = json!(gone);
    value["survivors"] = json!(left);
    let lines = render(value, None, &[]);
    wording(timeline(&lines).last().unwrap())
}

#[test]
fn every_outcome_fits_beside_the_longest_label() {
    let mut seen = BTreeSet::new();

    for (length, probe) in [(2, 2), (14, 10), (17, 11), (24, 64), (40, 11), (64, 64)] {
        let probes = [id(probe, 0), id(probe, 1)];

        for (total, ruled_out) in [(2, 1), (2, 2), (16, 1), (16, 15), (16, 16)] {
            let ids: Vec<_> = (0..total).map(|i| id(length, i)).collect();
            seen.extend([true, false].map(|matched| ending(&probes, &ids, ruled_out, matched)));
        }
    }

    assert_eq!(seen.len(), 7, "{seen:?}");
}

#[test]
fn long_probe_names_with_a_shared_start_keep_distinct_labels() {
    let probes: Vec<_> = (0..4).map(|i| id(64, i)).collect();
    let mut value = finding(&probes, false);
    let decisions: Vec<_> = probes[1..]
        .iter()
        .map(|probe| choice("propose", probe, &[id(2, 0), id(2, 1)]))
        .collect();
    value["decisions"] = json!(decisions);
    let lines = render(value, None, &[]);
    let labels: Vec<_> = timeline(&lines).iter().map(|line| &line[..5]).collect();
    assert_eq!(labels, ["  #1 ", "  #2 ", "  #3 ", "  #4 "]);
}

#[test]
fn every_reason_to_stop_fits() {
    for stop in [
        "first_match",
        "multiple_survivors",
        "inputs_exhausted",
        "incumbent_survived",
        "reopen_limit",
        "abstained",
        "request_limit",
        "invalid_proposal",
        "worker_failed",
        "insufficient_explanations",
        "one_survivor",
        "indistinguishable",
        "experiment_limit",
        "input_mutated",
        "invalid_evidence",
        "deadline_expired",
        "cancelled",
    ] {
        let mut value = finding(&["start".into()], false);
        value["stop_reason"] = json!(stop);
        let done = completion(json!("cancelled"), None);

        for attempts in [vec![], vec![settled(Stage::Challenge, &done)]] {
            let lines = render(value.clone(), None, &attempts);
            assert!(lines.iter().any(|line| line.starts_with("Research    ")));
        }
    }

    for reason in [
        "launch",
        "process",
        "protocol",
        "model",
        "quota",
        "unauthenticated",
        "refused",
    ] {
        let mut value = finding(&["start".into()], false);
        value["incomplete"] = json!({"stage": "challenge", "reason": reason});
        let lines = render(value, None, &[]);
        assert!(lines.iter().any(|line| line.contains("Replay      AVAIL")));
    }
}

#[test]
fn the_tallest_result_gives_up_blank_lines_and_keeps_every_finding() {
    let probes: Vec<_> = (0..4).map(|i| id(64, i)).collect();
    let rival = id(64, 9);
    // The last check failed, so its selection has no observation.
    let mut value = finding(&probes[..3], false);
    value["decisions"] = json!([
        choice("propose", &probes[1], &[id(64, 1), id(64, 2)]),
        choice("challenge", &probes[2], &[id(64, 2), rival.clone()]),
        choice("reopen", &probes[3], &[rival.clone(), id(64, 3)]),
    ]);
    value["contradicted_by"] = json!({id(64, 1): probes[1], id(64, 2): probes[2]});
    value["survivors"] = json!([rival]);
    value["unchecked"] = json!([probes[3]]);
    value["stop_reason"] = json!("invalid_evidence");
    let failure = Failure::Research("x".repeat(400));
    let usage = json!({"input_tokens": u64::MAX, "output_tokens": u64::MAX});
    let known = completion(json!("cancelled"), Some(usage));
    let unknown = completion(json!({"failed": "quota"}), None);
    let attempts = [
        settled(Stage::Propose, &known),
        settled(Stage::Challenge, &known),
        settled(Stage::Reopen, &unknown),
    ];
    let lines = render(value, Some(&failure), &attempts);
    assert_eq!(lines.len(), HEIGHT - 1, "{lines:#?}");

    for text in [
        "Result      UNRESOLVED",
        "Candidate   REJECTED",
        "Research    INCOMPLETE",
        "Evidence    VERIFIED",
        "Replay      REFUSED",
        &format!("Still fits  {rival}"),
        "Worker claim",
        "  #4 ",
        // The rival was tested once. Its last test and new rival never ran.
        "3 explanations tested · 2 ruled out · 1 still fits · 1 untested",
        "1 input unchecked",
        "3 worker attempts",
        "Reported tokens  36893488147419103230 input, 36893488147419103230 output",
        "(usage reported for 2 of 3 attempts)",
    ] {
        assert!(lines.iter().any(|line| line.starts_with(text)), "{text}");
    }
}
