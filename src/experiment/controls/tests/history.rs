//! Integrity of the recordings that predate linked records.

use super::*;

#[test]
fn a_failed_build_runs_nothing_and_settles_nothing() {
    let bytes = historical_fixture(suite(&cases()), exited(1, b""), |_| {
        panic!("a program without a build must not run")
    })
    .unwrap();
    let mut record: Value = serde_json::from_slice(&bytes).unwrap();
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

    for (field, value) in [("version", json!(99)), ("rule", json!("later"))] {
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
