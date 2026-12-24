//! Compare historical programs separately from the control verdicts.

use super::controls::{Capture, Exit};
use super::*;

#[test]
fn the_original_program_changes_its_answer_with_the_order_of_duplicates() {
    let saved = recorded();

    let frames = |id: &str| {
        let reading = saved
            .originals
            .iter()
            .find(|r| r.record.id == id && r.record.program == "sweep")
            .unwrap();
        assert!(reading.output.is_some());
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
        let bytes =
            controls::historical_fixture(suite, Capture::missing(Exit::Code(0)), |_| Capture {
                stdout: reading.output.clone().unwrap(),
                ..Capture::missing(Exit::Code(0))
            })
            .unwrap();
        let replay = controls::replay(&bytes, &digest(&bytes)).unwrap();
        assert!(
            replay.findings[0]
                .judgments
                .values()
                .all(|j| matches!(j, Judgment::Rejected(_)))
        );
    }
}
