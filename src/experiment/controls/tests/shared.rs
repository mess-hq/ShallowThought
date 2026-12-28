//! The common pair is embedded exactly as issued, with no final LF.
//! The simulated source and artifact are never executable.

mod held;
mod integrity;
mod nesting;
mod outcomes;
mod rows;

use std::num::NonZeroU64;

use serde_json::{Value, json};

use super::super::*;
use crate::experiment::bundle::digest;
use crate::experiment::execution::{Cleanup, Limits, Mode, Phase, Record, Status};

const BUILD: &[u8] = include_bytes!("b1.json");
const RUN: &[u8] = include_bytes!("r1.json");
const BUILD_SHA: &str = "f7e669c3a69d7e7362afbc36e451b560ec698b42092c7e8ee2cd1cc3948822b0";
const RUN_SHA: &str = "d3bc8cfe938100c0bef581e048ceb49a34bb51253be4d438b4c47cd1c326eb9c";
const INPUT: &str = r#"{"n":0}"#;
const ANSWER: &[u8] = br#"{"checks":[{"name":"positive","status":"fails","observations":["n"]}]}"#;
const WRONG: &[u8] = br#"{"checks":[{"name":"positive","status":"holds","observations":["n"]}]}"#;

#[test]
fn stdout_floor_counts_json_escapes_utf8_and_only_the_required_envelope() {
    let declaration = r#"{"version":1,"checks":[{"name":"µ\"s"},{"name":"a\\b"}]}"#;
    let shared = Format::SharedV1 {
        fields: vec!["value".into()],
    };
    let bare = r#"{"checks":[{"name":"µ\"s"},{"name":"a\\b"}]}"#;
    let versioned = r#"{"version":1,"checks":[{"name":"µ\"s"},{"name":"a\\b"}]}"#;
    assert_eq!(
        stdout_floor(declaration, &shared).unwrap(),
        bare.len() as u64
    );
    assert_eq!(
        stdout_floor(declaration, &Format::QuantitiesV1).unwrap(),
        versioned.len() as u64
    );
    assert!(stdout_floor(r#"{"version":2,"checks":[{"name":"x"}]}"#, &shared).is_err());
}

fn positive(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

fn pins() -> Pins {
    let limits = Limits {
        wall_ms: positive(1000),
        cpu_ms: positive(500),
        memory_bytes: positive(67_108_864),
        scratch_bytes: positive(1_048_576),
        processes: positive(1),
        stdout_bytes: positive(4096),
        stderr_bytes: positive(4096),
    };
    Pins {
        mode: Mode::Simulated,
        runner: "fixture-1".into(),
        toolchain: "fixture-go-1".into(),
        policy: "fixture-limits-1".into(),
        build: limits,
        run: limits,
    }
}

fn case(id: &str) -> Value {
    json!({
        "id": id,
        "reason": "Zero is not positive.",
        "exercises": [{"plan":"plan.stop","quote":"nonpositive"}],
        "target":"positive",
        "input":{"n":0},
        "expected":[{"name":"positive","status":"fails","observations":["n"]}]
    })
}

fn suite(cases: &[Value], checks: &[&str]) -> Suite {
    let checks: Vec<_> = checks.iter().map(|name| json!({"name":name})).collect();
    Suite::new(
        r#"{"stop":"Stop on a nonpositive number."}"#,
        &json!({"version":1,"checks":checks}).to_string(),
        "Report each named check with its support.",
        &json!({"version":1,"cases":cases}).to_string(),
    )
    .unwrap()
}

fn format() -> Format {
    Format::SharedV1 {
        fields: vec!["n".into(), "m".into()],
    }
}

fn attempts() -> impl FnMut(Phase) -> String {
    let mut next = 0;

    move |phase| match phase {
        Phase::Build => "b1".into(),
        Phase::Run => {
            next += 1;
            format!("r{next}")
        }
    }
}

fn frozen(cases: &[Value], pins: Pins) -> Evidence {
    Evidence::freeze(
        suite(cases, &["positive"]),
        1,
        format(),
        pins,
        [("sign", "source-v1")],
        attempts(),
    )
    .unwrap()
}

fn pair(build: &[u8], run: &[u8]) -> Result<(Vec<u8>, Replay), Error> {
    frozen(&[case("zero")], pins()).submit(&mut Ledger::default(), |request, input| {
        assert_eq!(request.source_sha256, digest(b"source-v1"));

        match input {
            None => {
                assert_eq!(request.attempt, "b1");
                Ok(build.to_vec())
            }
            Some(input) => {
                assert_eq!(request.attempt, "r1");
                assert_eq!(input, INPUT);
                assert_eq!(request.artifact, Some(digest(b"artifact-v1").as_str()));
                Ok(run.to_vec())
            }
        }
    })
}

fn edit(record: &[u8], change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut value: Value = serde_json::from_slice(record).unwrap();
    change(&mut value);
    serde_json::to_vec(&value).unwrap()
}

fn both((bytes, live): (Vec<u8>, Replay)) -> [Replay; 2] {
    let reopened = replay(&bytes, &digest(&bytes)).unwrap();
    assert_eq!(
        render("numbers", &live, "again"),
        render("numbers", &reopened, "again")
    );
    [live, reopened]
}

fn run_of<'a>(result: &'a Replay, case: &str) -> &'a Record {
    let Activity::Recorded(record, _) = &result.observations["sign"].runs[case] else {
        panic!("missing trial");
    };
    record
}

#[test]
fn the_exact_shared_pair_passes_on_admission_and_replay() {
    let (bytes, live) = pair(BUILD, RUN).unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();

    for (attempt, raw, hash) in [("b1", BUILD, BUILD_SHA), ("r1", RUN, RUN_SHA)] {
        let entry = &saved["captures"][attempt]["recorded"];
        assert_eq!(digest(raw), hash);
        assert_eq!(entry["raw"].as_str().unwrap().as_bytes(), raw);
        assert_eq!(entry["sha256"], hash);
    }

    for result in both((bytes, live)) {
        assert_eq!(result.findings[0].outcome(), Outcome::Passed);
        assert_eq!(result.findings[0].judgments["zero"], Judgment::Matched);
        let Activity::Recorded(build, _) = &result.observations["sign"].build else {
            panic!("missing build");
        };
        assert_eq!(serde_json::to_vec(build).unwrap(), BUILD);
        assert_eq!(serde_json::to_vec(run_of(&result, "zero")).unwrap(), RUN);
        assert_eq!(run_of(&result, "zero").stdout, ANSWER);
        let screen = render("numbers", &result, "again");
        assert!(screen.contains("simulated") && screen.contains("fixture-go-1"));
        assert!(screen.contains(&digest(b"artifact-v1")));
        assert!(screen.contains("PASSED THE LISTED CONTROLS"));
    }
}

#[test]
fn holds_is_wrong_behaviour_with_the_same_support() {
    let run = edit(RUN, |r| r["stdout"] = json!(WRONG));

    for result in both(pair(BUILD, &run).unwrap()) {
        let finding = &result.findings[0];
        assert_eq!(finding.outcome(), Outcome::Failed);
        let Judgment::Mismatch(diff) = &finding.judgments["zero"] else {
            panic!("expected a behavioural mismatch");
        };
        assert_eq!(diff[0].kind, Kind::State);
        let screen = render("numbers", &result, "again");
        assert!(screen.contains(INPUT));
        assert!(screen.contains("Expected        fails · cites n"));
        assert!(screen.contains("Observed        holds · cites n"));
    }
}

#[test]
fn shared_output_has_one_strict_dialect() {
    let good = std::str::from_utf8(ANSWER).unwrap();

    for bad in [
        format!("{good} {{}}"),
        good.replace("\"checks\":", "\"version\":1,\"checks\":"),
        good.replace("\"checks\":", "\"checks\":[],\"checks\":"),
        good.replace("\"status\"", "\"state\""),
        good.replace("\"status\"", "\"status\":\"fails\",\"status\""),
        good.replace("\"status\"", "\"quantities\":[],\"status\""),
        good.replace("\"fails\"", "{\"fails\":null}"),
        good.replace("\"fails\"", "\"unavailable\""),
        good.replace("[\"n\"]", "[\"n\",\"n\"]"),
        good.replace("[\"n\"]", "[\"m\"]"),
        good.replace("[\"n\"]", "[]"),
        good.replace("[\"n\"]", "[]").replace("fails", "blocked"),
        good.replace("positive", "another"),
        r#"{"checks":[]}"#.into(),
        r#"{"checks":[["positive","fails",["n"]]]}"#.into(),
        r#"{"version":1,"checks":[{"name":"positive","state":"fails","observations":["n"]}]}"#.into(),
        r#"{"checks":[{"name":"positive","status":"fails","observations":["n"]},{"name":"positive","status":"holds","observations":["n"]}]}"#.into(),
    ] {
        let run = edit(RUN, |r| r["stdout"] = json!(bad.as_bytes()));

        for result in both(pair(BUILD, &run).unwrap()) {
            assert_eq!(result.findings[0].outcome(), Outcome::Failed, "{bad}");
            assert!(matches!(result.findings[0].judgments["zero"], Judgment::Rejected(_)), "{bad}");
        }
    }
}

#[test]
fn complete_named_sets_ignore_order_and_compare_distinct_support() {
    let mut control = case("both");
    control["input"] = json!({"n":0,"m":1});
    control["expected"] = json!([
        {"name":"positive","status":"fails","observations":["n","m"]},
        {"name":"unknown","status":"blocked","observations":[]}
    ]);

    for (support, outcome) in [
        (json!(["m", "n"]), Outcome::Passed),
        (json!(["m"]), Outcome::Failed),
    ] {
        let evidence = Evidence::freeze(
            suite(&[control.clone()], &["positive", "unknown"]),
            1,
            format(),
            pins(),
            [("sign", "source-v1")],
            attempts(),
        )
        .unwrap();
        let output = json!({"checks":[
            {"name":"unknown","status":"blocked","observations":[]},
            {"name":"positive","status":"fails","observations":support}
        ]})
        .to_string();
        let captured = evidence
            .submit::<Error, _>(&mut Ledger::default(), |_, input| {
                Ok(match input {
                    None => BUILD.to_vec(),
                    Some(input) => edit(RUN, |r| {
                        r["input_sha256"] = digest(input.as_bytes()).into();
                        r["stdout"] = json!(output.as_bytes());
                    }),
                })
            })
            .unwrap();

        for result in both(captured) {
            let finding = &result.findings[0];
            assert_eq!(finding.outcome(), outcome);

            if outcome == Outcome::Failed {
                assert!(
                    matches!(&finding.judgments["both"], Judgment::Mismatch(d) if d[0].kind == Kind::Citation)
                );
            }
        }
    }
}

#[test]
fn reference_names_and_expected_answers_are_checked_before_dispatch() {
    let mut unknown = case("unknown");
    unknown["input"]["undeclared"] = 1.into();
    let mut absent = case("absent");
    absent["expected"][0]["observations"] = json!(["m"]);
    let mut repeated = case("repeated");
    repeated["expected"][0]["observations"] = json!(["n", "n"]);
    let mut empty = case("empty");
    empty["expected"][0]["observations"] = json!([]);

    for bad in [unknown, absent, repeated, empty] {
        assert!(
            Evidence::freeze(
                suite(&[bad], &["positive"]),
                1,
                format(),
                pins(),
                [("sign", "source-v1")],
                attempts()
            )
            .is_err()
        );
    }

    let mut data = json!({"version":1,"cases":[case("zero")]}).to_string();
    data = data.replace(INPUT, r#"{"n":0,"\u006e":1}"#);
    let duplicate = Suite::new(
        r#"{"stop":"Stop on a nonpositive number."}"#,
        r#"{"version":1,"checks":[{"name":"positive"}]}"#,
        "report the sign",
        &data,
    )
    .unwrap();
    let error = Evidence::freeze(
        duplicate,
        1,
        format(),
        pins(),
        [("sign", "source-v1")],
        attempts(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("repeated key"), "{error}");
}

#[test]
fn a_reviewed_or_isolated_record_cannot_change_the_checkers_authority() {
    for (mode, literal) in [
        (Mode::ReviewedFixture, "reviewed_fixture"),
        (Mode::Isolated, "isolated"),
    ] {
        let mut selected = pins();
        selected.mode = mode;
        let bundle = frozen(&[case("zero")], selected)
            .submit::<Error, _>(&mut Ledger::default(), |_, input| {
                let bytes = if input.is_some() { RUN } else { BUILD };
                Ok(edit(bytes, |r| r["mode"] = literal.into()))
            })
            .unwrap();

        for result in both(bundle) {
            let screen = render("numbers", &result, "again");
            assert!(
                screen.contains(literal) && screen.contains("Nothing here permits an experiment")
            );
            assert!(screen.contains(if mode == Mode::Isolated {
                "requires runner evidence"
            } else {
                "Not enforced"
            }));
        }
    }
}
