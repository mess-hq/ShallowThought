//! The suites, the reviewed programs and the conclusions of the committed
//! recording. None of these tests needs Go.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::controls::{Capture, Exit, Judgment, Kind, Outcome, Stream};
use super::domain::{By, checked};
use super::*;

fn recorded() -> Saved {
    Saved::open(Path::new(RECORDED), RECORDED_SHA256).unwrap()
}

fn cases(domain: &Domain) -> BTreeMap<String, Value> {
    let file: Value = serde_json::from_str(domain.cases.text).unwrap();
    let cases = file["cases"].as_array().unwrap().iter();
    cases
        .map(|case| (case["id"].as_str().unwrap().to_owned(), case.clone()))
        .collect()
}

type Wrong = &'static [(&'static str, Kind)];

/// Which cases each program gets wrong, and how. An empty list is a pass.
const CONCLUSIONS: [(&str, &str, Wrong); 5] = [
    ("sweep", "corrected", &[]),
    (
        "sweep",
        "last_row_wins",
        &[
            // One order hides the failure. The other blocks for a reason that
            // leaves out the scan it lost.
            ("tree-failed-then-ok", Kind::State),
            ("tree-ok-then-failed", Kind::Citation),
        ],
    ),
    (
        "sweep",
        "uneven_counts",
        &[
            ("tree-absent-label", Kind::State),
            ("tree-equal-counts", Kind::State),
            ("tree-mixed-samples", Kind::State),
        ],
    ),
    ("reversal", "corrected", &[]),
    (
        "reversal",
        "endpoints_only",
        &[("swapped-ends", Kind::State)],
    ),
];

#[test]
fn the_recording_tells_correct_programs_from_plausible_wrong_ones() {
    let saved = recorded();

    for (domain, replay) in &saved.replays {
        assert!(current(domain, replay).unwrap(), "{}", domain.name);
        assert!(matches!(replay.execution, Execution::Real { .. }));

        // A readable answer decided every one of them. None failed to parse.
        for finding in &replay.findings {
            assert!(
                finding
                    .judgments
                    .values()
                    .all(|j| matches!(j, Judgment::Matched | Judgment::Mismatch(_)))
            );
        }

        let positive = replay
            .findings
            .iter()
            .find(|f| f.program == "always_positive")
            .unwrap();
        assert!(!positive.judgments.values().any(|j| *j == Judgment::Matched));
    }

    for (domain, program, wrong) in CONCLUSIONS {
        let (_, replay) = saved
            .replays
            .iter()
            .find(|(d, _)| d.name == domain)
            .unwrap();
        let finding = replay
            .findings
            .iter()
            .find(|f| f.program == program)
            .unwrap();
        let observed: Vec<_> = finding
            .judgments
            .iter()
            .filter_map(|(id, judgment)| match judgment {
                Judgment::Mismatch(differences) => Some((id.as_str(), differences[0].kind)),
                _ => None,
            })
            .collect();
        assert_eq!(observed, wrong, "{domain} {program}");

        let outcome = match wrong {
            [] => Outcome::Passed,
            _ => Outcome::Failed,
        };

        assert_eq!(finding.outcome(), outcome);
        assert_eq!(finding.decisive.as_deref(), wrong.first().map(|w| w.0));
    }
}

#[test]
fn the_screen_leads_with_the_lost_scan() {
    let screen = verify(Path::new(RECORDED), RECORDED_SHA256).unwrap();

    for line in [
        "Decisive case   tree-failed-then-ok · 5 observations",
        "Required check  tree_frames_distinguishable",
        "Expected        blocked · cites o1 o2 o5",
        "Observed        holds · cites o1 o2",
        "Decisive case   swapped-ends · 2 observations",
        "Checkout        Holds the same controls and programs",
    ] {
        assert!(screen.contains(line), "{line}");
    }

    assert_eq!(screen.matches("PASSED THE LISTED CONTROLS").count(), 4);
}

#[test]
fn a_changed_recording_is_refused_before_any_conclusion() {
    let copy = tempfile::tempdir().unwrap();
    let names = ["sweep.json", "reversal.json", "originals.json", SUMS];

    for name in names {
        fs::copy(Path::new(RECORDED).join(name), copy.path().join(name)).unwrap();
    }

    assert!(verify(copy.path(), RECORDED_SHA256).is_ok());

    for name in names {
        let path = copy.path().join(name);
        let whole = fs::read(&path).unwrap();
        fs::write(&path, [&whole[..], b" "].concat()).unwrap();
        let refused = verify(copy.path(), RECORDED_SHA256).unwrap_err();
        assert!(
            matches!(refused, Error::Controls(controls::Error::Untrusted)),
            "{name}: {refused}"
        );
        fs::write(&path, whole).unwrap();
    }

    fs::remove_file(copy.path().join("reversal.json")).unwrap();
    assert!(verify(copy.path(), RECORDED_SHA256).is_err());
}

fn observations(case: &Value) -> BTreeMap<String, Value> {
    let rows = case["input"]["observations"].as_array().unwrap().iter();
    rows.map(|row| (row["id"].as_str().unwrap().to_owned(), row.clone()))
        .collect()
}

fn differences(a: &Value, b: &Value) -> usize {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            keys.into_iter()
                .map(|key| match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => differences(a, b),
                    _ => 1,
                })
                .sum()
        }
        _ => usize::from(a != b),
    }
}

#[test]
fn each_broken_sweep_record_changes_one_fact_of_the_baseline() {
    let cases = cases(&DOMAINS[0]);
    let baseline = observations(&cases["baseline"]);
    assert_eq!((DOMAINS[0].name, cases.len()), ("sweep", 17));

    for (id, case) in &cases {
        let rows = observations(case);
        let changed: usize = baseline
            .keys()
            .chain(rows.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|row| match (baseline.get(row), rows.get(row)) {
                (Some(a), Some(b)) => differences(a, b),
                _ => 1,
            })
            .sum();
        let expected = usize::from(!["baseline", "reordered"].contains(&id.as_str()));
        assert_eq!(changed, expected, "{id}");
    }

    // The duplicate is the same scan with a failed exit, in both orders.
    let (first, second) = (&cases["tree-failed-then-ok"], &cases["tree-ok-then-failed"]);
    let mut copy = observations(first)["o5"].clone();
    copy["id"] = "o1".into();
    copy["exit"] = 0.into();
    assert_eq!(copy, baseline["o1"]);
    assert_eq!(observations(first), observations(second));
    assert_ne!(first["input"], second["input"]);
    assert_eq!(first["expected"], second["expected"]);
}

#[test]
fn the_original_program_changes_its_answer_with_the_order_of_duplicates() {
    let saved = recorded();

    let frames = |id: &str| {
        let reading = saved
            .originals
            .iter()
            .find(|r| r.record.id == id && r.record.program == "sweep")
            .unwrap();
        assert_eq!(reading.output.exit, Exit::Code(0));
        reading.comparison.as_ref().unwrap().observed["tree_frames_distinguishable"]
            .clone()
            .unwrap()
    };

    assert_eq!(frames("valid-pairs"), "holds");
    assert_eq!(frames("failed-then-ok"), "holds");
    assert_eq!(frames("ok-then-failed"), "blocked");
    // Its second flaw. Equal counts under separate labels are distinguishable.
    assert_eq!(frames("equal-counts"), "fails");

    let differs: Vec<_> = saved
        .originals
        .iter()
        .filter(|r| !r.comparison.as_ref().unwrap().differs.is_empty())
        .map(|r| r.record.id.as_str())
        .collect();
    assert_eq!(differs, ["failed-then-ok", "equal-counts", "always-pass"]);
}

#[test]
fn original_records_hold_the_facts_and_answers_of_their_v1_cases() {
    for record in originals::records().unwrap() {
        let domain = match record.program.as_str() {
            "reversal" => &DOMAINS[1],
            _ => &DOMAINS[0],
        };

        let case = &cases(domain)[&record.like];
        let input = record.input();

        for (name, state) in &record.expected {
            let name = match name.as_str() {
                "mirrored" => "reversal_valid",
                name => name,
            };

            let expected = case["expected"].as_array().unwrap().iter();
            let expected = expected.clone().find(|c| c["name"] == name).unwrap();
            assert_eq!(expected["state"], **state, "{}", record.id);
        }

        let rows = case["input"]["observations"].as_array().unwrap();

        if domain.name == "reversal" {
            for row in rows {
                assert_eq!(input[row["list"].as_str().unwrap()], row["items"]);
            }

            continue;
        }

        let scans = input["scans"].as_array().unwrap();
        assert_eq!(scans.len(), rows.len());

        for (scan, row) in scans.iter().zip(rows) {
            for (old, new) in [
                ("workload", "workload"),
                ("round", "round"),
                ("tool", "tool"),
                ("exit", "exit"),
                ("allocated_bytes", "allocated_bytes"),
                ("user_frames", "samples"),
            ] {
                assert_eq!(scan[old], row[new], "{} {old}", record.id);
            }

            for (old, new) in [("user_s", "user_us"), ("system_s", "system_us")] {
                let micros = (scan[old].as_f64().unwrap() * 1e6).round() as i64;
                assert_eq!(micros, row[new], "{} {old}", record.id);
            }
        }
    }
}

/// Seen as v1 responses, the old outputs are refused. Nothing repairs them.
#[test]
fn original_outputs_never_enter_the_v1_comparison() {
    for reading in recorded().originals {
        let domain = match reading.record.program.as_str() {
            "reversal" => &DOMAINS[1],
            _ => &DOMAINS[0],
        };

        let suite = domain.suite().unwrap();
        let controls = suite.controls().unwrap();
        let mut evidence = Evidence::new(suite, Execution::Simulated).unwrap();
        let built = Capture {
            exit: Exit::Code(0),
            elapsed_ms: 0,
            stdout: Stream::new(b""),
            stderr: Stream::new(b""),
        };
        evidence
            .submit::<Error>(&controls, "original", b"", built, |_| {
                Ok(reading.output.clone())
            })
            .unwrap();
        let bytes = evidence.to_bytes().unwrap();
        let replay = controls::replay(&bytes, &digest(&bytes)).unwrap();
        assert!(
            replay.findings[0]
                .judgments
                .values()
                .all(|j| matches!(j, Judgment::Rejected(_)))
        );
    }
}

fn plan(domain: &Domain) -> Value {
    serde_json::from_str(domain.plan.text).unwrap()
}

#[test]
fn every_suite_and_program_matches_its_pin() {
    for domain in &DOMAINS {
        let suite = domain.suite().unwrap();
        suite.controls().unwrap();
        assert_eq!(suite.plan_sha256(), domain.plan.sha256);
        assert!(domain.programs().unwrap().len() >= 3);
    }

    // The historical recording alone cannot tell us if the scripted
    // author has since started returning a different source.
    for original in &originals::PROGRAMS {
        original.source().unwrap();
    }

    let source = DOMAINS[0].programs().unwrap()[0].source;
    let drifted = format!("{source}\n");
    assert!(matches!(
        checked(&drifted, &digest(source.as_bytes())),
        Err(Error::Drift)
    ));
}

#[test]
fn an_absent_label_is_unknown_and_a_measured_zero_counts() {
    let cases = cases(&DOMAINS[0]);
    let frames = |id: &str| {
        cases[id]["expected"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "tree_frames_distinguishable")
            .unwrap()["state"]
            .clone()
    };

    let absent = "tree-absent-label";
    let zero = "tree-measured-zero";
    assert!(
        observations(&cases[absent])["o1"]["samples"]
            .get("construction")
            .is_none()
    );
    assert_eq!(observations(&cases[zero])["o1"]["samples"]["polling"], 0);
    assert_eq!(frames(absent), "blocked");
    assert_eq!(frames(zero), "holds");
}

/// The wrong programs keep every mapping that `prepare` asks of a draft.
/// Reading the mapping therefore cannot tell them from the correct one.
#[test]
fn right_and_wrong_programs_declare_every_plan_reference() {
    for domain in &DOMAINS {
        let comparisons = plan(domain)["comparisons"].as_array().unwrap().len();
        let mut wanted: BTreeSet<_> = (1..=comparisons)
            .flat_map(|i| {
                ["hold_fixed", "measure", "correctness"]
                    .map(|name| format!("plan.comparisons[{i}].{name}"))
            })
            .collect();
        wanted.insert("plan.stop".into());

        for program in domain.programs().unwrap() {
            let entry = program.entry;
            let named: BTreeSet<_> = entry.coverage.iter().map(|c| c.plan.clone()).collect();
            assert_eq!(named, wanted, "{} {}", domain.name, entry.name);
            assert!(!entry.claim.is_empty());

            for coverage in entry.coverage {
                match coverage.by {
                    By::Source { first, last } => {
                        assert!(1 <= first && first <= last);
                        assert!(last <= program.source.lines().count());
                    }
                    By::Owner { duty } => assert!(!duty.is_empty()),
                }
            }
        }
    }
}

#[test]
fn the_comparison_names_no_domain() {
    for source in [
        include_str!("../../src/experiment/controls/mod.rs"),
        include_str!("../../src/experiment/controls/contract.rs"),
        include_str!("../../src/experiment/controls/suite.rs"),
        include_str!("../../src/experiment/controls/compare.rs"),
        include_str!("../../src/experiment/controls/evidence.rs"),
        include_str!("../../src/experiment/controls/report.rs"),
    ] {
        let source = source.to_lowercase();

        for word in [
            "sweep",
            "gdu",
            "polling",
            "reversal",
            "mirror",
            "std::process",
        ] {
            assert!(!source.contains(word), "{word}");
        }
    }
}
