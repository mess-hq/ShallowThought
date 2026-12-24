//! A third, invented domain. Its shelf and boxes appear in no example, so
//! nothing here can pass because the comparison knows Sweep or lists.

use serde_json::{Value, json};

use super::*;
use crate::experiment::bundle::digest;

const PLAN: &str = r#"{"comparisons":[{"measure":"Measure each box in cm."}],"stop":"Stop if a box is unmeasured."}"#;

// Serialized with sorted keys and no spaces, so an edit through `Value` below
// leaves the bytes of everything it does not touch alone.
fn contract() -> String {
    json!({"version": 1, "checks": [
        {"name": "measured", "quantities": [{"name": "width", "unit": "cm"}]},
        {"name": "fits"},
    ]})
    .to_string()
}

fn suite(cases: &Value) -> Suite {
    let cases = json!({"version": 1, "cases": cases}).to_string();
    Suite::new(PLAN, &contract(), "guide", &cases).unwrap()
}

fn case(id: &str, boxes: &[&str], expected: Value) -> Value {
    let observations: Vec<_> = boxes.iter().map(|id| json!({"id": id})).collect();
    json!({
        "id": id, "reason": "A reason.", "target": "fits",
        "exercises": [{"plan": "plan.comparisons[1].measure", "quote": "each box"}],
        "input": {"version": 1, "observations": observations},
        "expected": expected,
    })
}

fn fitting(ids: &[&str]) -> Value {
    json!([
        {"name": "measured", "state": "holds", "observations": ids,
         "quantities": [{"name": "width", "value": 30, "unit": "cm"}]},
        {"name": "fits", "state": "holds", "observations": ids},
    ])
}

fn unmeasured(ids: &[&str]) -> Value {
    json!([
        {"name": "measured", "state": "blocked", "observations": ids},
        {"name": "fits", "state": "blocked", "observations": ids},
    ])
}

/// Three controls. The two that expect a block differ in size.
fn cases() -> Value {
    json!([
        case("fit", &["a", "b"], fitting(&["a", "b"])),
        case("large", &["a", "b", "c"], unmeasured(&["a", "b", "c"])),
        case("small", &["a"], unmeasured(&["a"])),
    ])
}

fn text(checks: &Value) -> Capture {
    let mut output = json!({"version": 1, "checks": checks}).to_string();
    output.push('\n');
    exited(0, output.as_bytes())
}

fn exited(status: i32, stdout: &[u8]) -> Capture {
    Capture {
        exit: Exit::Code(status),
        elapsed_ms: 1,
        stdout: Stream::new(stdout),
        stderr: Stream::new(b""),
    }
}

fn ids(input: &str) -> Vec<String> {
    let record: Value = serde_json::from_str(input).unwrap();
    record["observations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_owned())
        .collect()
}

fn correct(input: &str) -> Capture {
    let ids = ids(input);
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    text(&if ids.len() == 2 {
        fitting(&ids)
    } else {
        unmeasured(&ids)
    })
}

fn evidence(mut run: impl FnMut(&str) -> Capture) -> Value {
    let suite = suite(&cases());
    let controls = suite.controls().unwrap();
    let mut evidence = Evidence::new(suite, Execution::Simulated).unwrap();
    evidence
        .submit::<Error>(&controls, "program", b"source", exited(0, b""), |input| {
            Ok(run(input))
        })
        .unwrap();
    serde_json::from_slice(&evidence.to_bytes().unwrap()).unwrap()
}

/// Replay with a digest of these very bytes, so only the record can object.
fn again(evidence: &Value) -> Result<Replay, Error> {
    let bytes = serde_json::to_vec(evidence).unwrap();
    replay(&bytes, &digest(&bytes))
}

fn finding(run: impl FnMut(&str) -> Capture) -> Finding {
    again(&evidence(run)).unwrap().findings.remove(0)
}

#[test]
fn a_pass_needs_every_planned_case_to_match() {
    let passed = finding(correct);
    assert_eq!(passed.outcome(), Outcome::Passed);
    assert_eq!((passed.judgments.len(), passed.decisive), (3, None));
}

#[test]
fn states_are_literal_strings_on_both_sides_of_the_comparison() {
    for state in [
        json!({"holds": null}),
        json!({"fails": null}),
        json!({"blocked": null}),
        json!(["holds"]),
        Value::Null,
        json!("unknown"),
    ] {
        let mut controls = cases();
        controls[0]["expected"][0]["state"] = state.clone();
        assert!(suite(&controls).controls().is_err(), "{state}");

        let mut checks = fitting(&["a", "b"]);
        checks[0]["state"] = state;
        let found = finding(|_| text(&checks));
        assert!(matches!(found.judgments["fit"], Judgment::Rejected(_)));
    }
}

#[test]
fn each_broken_response_is_refused_without_becoming_wrong_behaviour() {
    let whole = |checks: Value| text(&checks).stdout.bytes().unwrap().to_vec();
    let good = fitting(&["a", "b"]);

    let with = |edit: &dyn Fn(&mut Value)| {
        let mut checks = good.clone();
        edit(&mut checks);
        whole(checks)
    };

    let width = |value: i64, unit: &str| json!({"name": "width", "value": value, "unit": unit});
    let mut trailing = whole(good.clone());
    trailing.extend(b"done\n");
    let mut second = whole(good.clone());
    second.extend(whole(good.clone()));

    for (output, reason) in [
        (b"".to_vec(), "not one response"),
        (b"{\"fits\":true}".to_vec(), "not one response"),
        (trailing, "trailing characters"),
        (second, "trailing characters"),
        (b"\xff".to_vec(), "not text"),
        (with(&|c| c[0]["state"] = "pass".into()), "unknown variant"),
        (with(&|c| c[0]["note"] = "ok".into()), "unknown field"),
        (
            with(&|c| c[0]["quantities"][0]["value"] = json!(30.5)),
            "invalid type",
        ),
        (
            with(&|c| drop(c.as_array_mut().unwrap().pop())),
            "fits is missing",
        ),
        (
            with(&|c| c[1] = c[0].clone()),
            "measured is reported more than once",
        ),
        (
            with(&|c| c[1]["name"] = "everything".into()),
            "everything is not in the contract",
        ),
        (
            with(&|c| c[1]["observations"][0] = "z".into()),
            "fits cites z, which is not in the record",
        ),
        (
            with(&|c| c[1]["observations"][0] = "b".into()),
            "fits cites b more than once",
        ),
        (
            with(&|c| c[1]["observations"] = json!([])),
            "fits holds without citing an observation",
        ),
        (
            with(&|c| c[0]["quantities"][0] = width(300, "mm")),
            "measured reports width in mm, not cm",
        ),
        (
            with(&|c| c[0]["quantities"] = json!([width(30, "cm"), width(31, "cm")])),
            "measured reports width more than once",
        ),
        (
            with(&|c| c[1]["quantities"] = json!([width(30, "cm")])),
            "fits reports width, which is not in the contract",
        ),
        (
            with(&|c| drop(c[0].as_object_mut().unwrap().remove("quantities"))),
            "measured holds without width",
        ),
        (
            with(&|c| c[0]["state"] = "blocked".into()),
            "measured is blocked but reports width",
        ),
    ] {
        let found = finding(|input| match ids(input).len() {
            2 => exited(0, &output),
            _ => correct(input),
        });
        assert_eq!(found.outcome(), Outcome::Failed, "{reason}");
        assert_eq!(found.decisive.as_deref(), Some("fit"), "{reason}");
        match &found.judgments["fit"] {
            Judgment::Rejected(problem) => assert!(problem.contains(reason), "{problem}"),
            other => panic!("{reason}: {other:?}"),
        }
    }

    let version = finding(|_| exited(0, br#"{"version":2,"checks":[]}"#));
    assert!(matches!(&version.judgments["fit"], Judgment::Rejected(p) if p.contains("version")));
    let crashed = finding(|input| exited(2, correct(input).stdout.bytes().unwrap()));
    assert!(matches!(&crashed.judgments["fit"], Judgment::Rejected(p) if p.contains("status 2")));
}

#[test]
fn a_wrong_state_leads_then_the_smallest_record_whatever_ran_first() {
    // Wrong on both blocked cases. The smaller one is enough to show it.
    let positive = |input: &str| {
        let ids = ids(input);
        text(&fitting(
            &ids.iter().map(String::as_str).collect::<Vec<_>>(),
        ))
    };

    let mut record = evidence(positive);
    let first = again(&record).unwrap();
    let report = render("boxes", &first, "again");
    assert_eq!(first.findings[0].decisive.as_deref(), Some("small"));

    let Judgment::Mismatch(differences) = &first.findings[0].judgments["small"] else {
        panic!("expected wrong behaviour");
    };
    assert_eq!(differences.len(), 2);
    assert_eq!(
        (differences[0].kind, differences[0].check.as_str()),
        (Kind::State, "fits")
    );

    record["programs"][0]["runs"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert_eq!(render("boxes", &again(&record).unwrap(), "again"), report);

    // A wrong state on the large record outranks a wrong citation on the small.
    let mixed = finding(|input| match ids(input).len() {
        1 => text(&unmeasured(&[])),
        3 => positive(input),
        _ => correct(input),
    });
    assert_eq!(mixed.decisive.as_deref(), Some("large"));
    assert!(matches!(
        mixed.judgments["small"], Judgment::Mismatch(ref d) if d[0].kind == Kind::Citation
    ));
}

#[test]
fn the_order_of_controls_changes_no_conclusion() {
    let mut shuffled = cases();
    shuffled.as_array_mut().unwrap().reverse();

    let found = |cases: &Value| {
        let suite = suite(cases);
        let controls = suite.controls().unwrap();
        let mut evidence = Evidence::new(suite, Execution::Simulated).unwrap();
        let positive = |_: &str| text(&fitting(&["a"]));
        evidence
            .submit::<Error>(&controls, "program", b"source", exited(0, b""), |input| {
                Ok(positive(input))
            })
            .unwrap();
        let bytes = evidence.to_bytes().unwrap();
        let mut replayed = replay(&bytes, &digest(&bytes)).unwrap();
        format!("{:?}", replayed.findings.remove(0))
    };

    assert_eq!(found(&cases()), found(&shuffled));
}

#[test]
fn quantities_are_compared_after_the_state() {
    let found = finding(|input| {
        let mut checks = fitting(&["a", "b"]);
        checks[0]["quantities"][0]["value"] = 31.into();
        match ids(input).len() {
            2 => text(&checks),
            _ => correct(input),
        }
    });
    let Judgment::Mismatch(differences) = &found.judgments["fit"] else {
        panic!("expected wrong behaviour");
    };
    assert_eq!(differences[0].kind, Kind::Quantity);
    assert_eq!(differences[0].expected.quantities["width"].value, 30);
    assert_eq!(differences[0].observed.quantities["width"].value, 31);
}

#[test]
fn a_timeout_is_incomplete_and_never_hides_a_confirmed_mismatch() {
    let slow = finding(|input| match ids(input).len() {
        3 => Capture::missing(Exit::TimedOut),
        _ => correct(input),
    });
    assert_eq!(slow.outcome(), Outcome::Incomplete);
    assert_eq!(slow.decisive.as_deref(), Some("large"));

    let both = finding(|input| match ids(input).len() {
        3 => Capture::missing(Exit::TimedOut),
        1 => text(&fitting(&["a"])),
        _ => correct(input),
    });
    assert_eq!(both.outcome(), Outcome::Failed);
    assert_eq!(both.decisive.as_deref(), Some("small"));

    for exit in [Exit::Stopped("signal 9".into()), Exit::NotStarted] {
        let stopped = finding(|_| Capture::missing(exit.clone()));
        assert_eq!(stopped.outcome(), Outcome::Incomplete);
    }
}

#[test]
fn a_failed_build_runs_nothing_and_settles_nothing() {
    let suite = suite(&cases());
    let controls = suite.controls().unwrap();
    let mut evidence = Evidence::new(suite, Execution::Simulated).unwrap();
    evidence
        .submit::<Error>(&controls, "program", b"source", exited(1, b""), |_| {
            panic!("a program without a build must not run")
        })
        .unwrap();
    let mut record: Value = serde_json::from_slice(&evidence.to_bytes().unwrap()).unwrap();
    assert_eq!(
        again(&record).unwrap().findings[0].outcome(),
        Outcome::Incomplete
    );

    record["programs"][0]["runs"][0]["output"]["exit"] = json!({"code": 0});
    refused(&record, "ran without a successful build");
}

#[track_caller]
fn refused(record: &Value, reason: &str) {
    match again(record) {
        Err(Error::Inconsistent(problem)) => assert!(problem.contains(reason), "{problem}"),
        other => panic!("{reason}: {other:?}"),
    }
}

#[test]
fn a_changed_or_incomplete_record_reaches_no_conclusion() {
    let whole = evidence(correct);
    let bytes = serde_json::to_vec(&whole).unwrap();
    let trusted = digest(&bytes);
    assert!(replay(&bytes, &trusted).is_ok());
    let mut longer = bytes.clone();
    longer.push(b' ');
    assert!(matches!(replay(&longer, &trusted), Err(Error::Untrusted)));

    // Each edit below arrives with a fresh digest of the whole file.
    let edited = |edit: &dyn Fn(&mut Value)| {
        let mut record = whole.clone();
        edit(&mut record);
        record
    };

    let runs = |r: &mut Value| r["programs"][0]["runs"].as_array_mut().unwrap().clone();

    refused(
        &edited(&|r| r["suite"]["cases"]["cases"][0]["reason"] = "Another.".into()),
        "controls were changed",
    );
    refused(
        &edited(&|r| r["suite"]["plan"]["stop"] = "Never stop.".into()),
        "controls were changed",
    );
    refused(
        &edited(&|r| r["suite"]["contract"]["checks"][1]["name"] = "fit".into()),
        "controls were changed",
    );
    refused(
        &edited(&|r| r["programs"][0]["runs"][0]["output"]["stdout"]["text"] = "{}".into()),
        "output of program on fit",
    );
    refused(
        &edited(&|r| drop(r["programs"][0]["runs"].as_array_mut().unwrap().remove(1))),
        "program on large is missing",
    );
    refused(
        &edited(&|r| r["programs"][0]["runs"][1] = runs(r)[0].clone()),
        "program on fit is recorded more than once",
    );
    refused(
        &edited(&|r| r["programs"][0]["runs"][0]["case"] = "other".into()),
        "not a planned case",
    );
    refused(&edited(&|r| r["programs"] = json!([])), "no program");
    refused(
        &edited(&|r| {
            let program = r["programs"][0].clone();
            r["programs"].as_array_mut().unwrap().push(program);
        }),
        "program is recorded more than once",
    );

    for (field, value) in [("version", json!(2)), ("rule", json!("later"))] {
        let record = edited(&|r| r[field] = value.clone());
        assert!(matches!(again(&record), Err(Error::Rule)), "{field}");
    }
}

// The suite digest is recomputed too, so only the digests kept with each run
// can still tell that a record or an answer is not the one that was used.
#[test]
fn an_input_or_answer_cannot_change_under_a_recomputed_suite_digest() {
    let whole = evidence(correct);

    for (at, value, reason) in [
        (
            "input",
            json!({"version": 1, "observations": [{"id": "a"}, {"id": "b"}, {"id": "d"}]}),
            "input of program on fit",
        ),
        (
            "expected",
            unmeasured(&["a", "b"]),
            "expected answer of program on fit",
        ),
    ] {
        let mut record = whole.clone();
        record["suite"]["cases"]["cases"][0][at] = value;
        let suite: Suite = serde_json::from_value(record["suite"].clone()).unwrap();
        record["suite_sha256"] = suite.sha256().unwrap().into();
        refused(&record, reason);
    }
}

#[test]
fn controls_that_could_not_test_their_claim_are_refused() {
    let fit = || case("fit", &["a", "b"], fitting(&["a", "b"]));

    let edited = |edit: &dyn Fn(&mut Value)| {
        let mut case = fit();
        edit(&mut case);
        json!([case])
    };

    for (cases, reason) in [
        (json!([]), "with cases"),
        (json!([fit(), fit()]), "more than once"),
        (edited(&|c| c["reason"] = " ".into()), "give a reason"),
        (edited(&|c| c["exercises"] = json!([])), "give a reason"),
        (
            edited(&|c| c["exercises"][0]["quote"] = "every box".into()),
            "does not say",
        ),
        (
            edited(&|c| c["exercises"][0]["plan"] = "plan.comparisons[0].measure".into()),
            "does not say",
        ),
        (
            edited(&|c| c["target"] = "tidy".into()),
            "tidy is not in the contract",
        ),
        (
            edited(&|c| c["input"]["observations"][1]["id"] = "a".into()),
            "unique observation IDs",
        ),
        (
            edited(&|c| c["expected"][1]["observations"] = json!(["z"])),
            "not in the record",
        ),
        (
            edited(&|c| drop(c["expected"].as_array_mut().unwrap().pop())),
            "fits is missing",
        ),
    ] {
        match suite(&cases).controls() {
            Err(Error::Controls(problem)) => assert!(problem.contains(reason), "{problem}"),
            other => panic!("{reason}: {other:?}"),
        }
    }
}

#[test]
fn a_report_escapes_what_a_program_wrote() {
    let record = evidence(|_| exited(0, b"\x1b[2J{}"));
    let report = render("boxes", &again(&record).unwrap(), "again");
    assert!(!report.contains('\u{1b}'));
    let named = evidence(|input| {
        let mut checks = fitting(&["a", "b"]);
        checks[1]["name"] = "\u{1b}[2J\nPASSED".into();
        match ids(input).len() {
            2 => text(&checks),
            _ => correct(input),
        }
    });
    let report = render("boxes", &again(&named).unwrap(), "again");
    assert!(!report.contains('\u{1b}') && report.contains(r"\u{1b}[2J\nPASSED"));
}
