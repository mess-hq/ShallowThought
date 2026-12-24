//! The common test vector of shared contract v1. The runner has to write the
//! very bytes that the checker's own suite holds and reads.

use serde_json::{Value, json};

use super::super::supervise::End;
use super::at_least_one;
use crate::experiment::bundle::digest;
use crate::experiment::execution::{
    Cleanup, Limits, Mode, Observation, Phase, Record, STREAM_CAP, Status, Subject,
};

const BUILD: &str = "f7e669c3a69d7e7362afbc36e451b560ec698b42092c7e8ee2cd1cc3948822b0";
const RUN: &str = "d3bc8cfe938100c0bef581e048ceb49a34bb51253be4d438b4c47cd1c326eb9c";
const BUILD_BYTES: &[u8] = include_bytes!("../../../controls/tests/b1.json");
const RUN_BYTES: &[u8] = include_bytes!("../../../controls/tests/r1.json");
const STDIN: &str = r#"{"n":0}"#;
const STDOUT: &str = r#"{"checks":[{"name":"positive","status":"fails","observations":["n"]}]}"#;

fn subject(phase: Phase) -> Subject {
    let (attempt, input_sha256) = match phase {
        Phase::Build => ("b1", None),
        Phase::Run => ("r1", Some(digest(STDIN.as_bytes()))),
    };

    Subject {
        phase,
        mode: Mode::Simulated,
        attempt: attempt.into(),
        source_sha256: digest(b"source-v1"),
        artifact_sha256: Some(digest(b"artifact-v1")),
        input_sha256,
        runner: "fixture-1".into(),
        toolchain: "fixture-go-1".into(),
        policy: "fixture-limits-1".into(),
        limits: Limits {
            wall_ms: at_least_one(1000),
            cpu_ms: at_least_one(500),
            memory_bytes: at_least_one(67_108_864),
            scratch_bytes: at_least_one(1_048_576),
            processes: at_least_one(1),
            stdout_bytes: at_least_one(4096),
            stderr_bytes: at_least_one(4096),
        },
    }
}

fn observed(stdout: &[u8]) -> Observation {
    Observation {
        status: Status::Exit,
        code: Some(0),
        cleanup: Cleanup::Confirmed,
        truncated: false,
        elapsed_ms: 5,
        cpu_ms: None,
        peak_bytes: None,
        stdout: stdout.into(),
        stderr: vec![],
    }
}

fn parsed(record: &Record) -> Value {
    serde_json::from_slice(&record.encode().unwrap()).unwrap()
}

#[test]
fn the_common_vector_has_the_agreed_bytes() {
    let build = Record::new(subject(Phase::Build), observed(b""));
    let run = Record::new(subject(Phase::Run), observed(STDOUT.as_bytes()));

    for (record, bytes, sha256) in [(&build, BUILD_BYTES, BUILD), (&run, RUN_BYTES, RUN)] {
        assert_eq!(record.encode().unwrap(), bytes);
        assert_eq!(digest(bytes), sha256);
        assert_eq!(&Record::decode(bytes).unwrap(), record);
    }

    let run = run.encode().unwrap();
    assert_ne!(run.last(), Some(&b'\n'));

    // Pin the producer order apart from the digest, for a readable failure.
    let text = String::from_utf8(run).unwrap();
    let keys = [
        "version",
        "phase",
        "mode",
        "attempt",
        "source_sha256",
        "artifact_sha256",
        "input_sha256",
        "runner",
        "toolchain",
        "policy",
        "limits",
        "wall_ms",
        "cpu_ms",
        "memory_bytes",
        "scratch_bytes",
        "processes",
        "stdout_bytes",
        "stderr_bytes",
        "status",
        "code",
        "cleanup",
        "truncated",
        "elapsed_ms",
        "cpu_ms",
        "peak_bytes",
        "stdout",
        "stderr",
    ];
    let mut rest = text.as_str();

    for key in keys {
        let (_, after) = rest.split_once(&format!("\"{key}\":")).unwrap();
        rest = after;
    }
}

#[test]
fn an_invalid_byte_and_a_convincing_timeout_are_kept_as_they_are() {
    let run = Record::new(subject(Phase::Run), observed(&[255]));
    assert_eq!(parsed(&run)["stdout"], json!([255]));
    assert_eq!(parsed(&run)["status"], "exit");

    let late = Observation {
        status: Status::Timeout,
        code: None,
        ..observed(STDOUT.as_bytes())
    };
    assert!(!late.clean());
    let late = parsed(&Record::new(subject(Phase::Run), late));
    assert_eq!(late["status"], "timeout");
    assert_eq!(late["code"], Value::Null);
    assert_eq!(late["stdout"], json!(STDOUT.as_bytes()));
}

/// Systems report signed numbers and the record has no negative ones. Zero
/// is an exit code and never a signal.
#[test]
fn an_unreadable_ending_is_never_given_another_number() {
    assert_eq!(End::read(Some(0), None), End::Exit(0));
    assert_eq!(End::read(Some(255), None), End::Exit(255));
    assert_eq!(End::read(None, Some(9)), End::Signal(9));

    for (code, signal) in [
        (Some(-1), None),
        (None, Some(-9)),
        (None, Some(0)),
        (None, None),
    ] {
        let End::Io(reason) = End::read(code, signal) else {
            panic!("{code:?} and {signal:?} were taken for an ending");
        };
        assert!(reason.starts_with("unreadable exit status"), "{reason}");
    }
}

#[test]
fn every_name_in_the_contract_is_spelled_as_agreed() {
    let names = json!([
        [Phase::Build, Phase::Run],
        [Mode::Simulated, Mode::ReviewedFixture, Mode::Isolated],
        [Cleanup::NotStarted, Cleanup::Confirmed, Cleanup::Unknown],
        [
            Status::Exit,
            Status::Signal,
            Status::Timeout,
            Status::ResourceLimit,
            Status::OutputLimit,
            Status::Cancelled,
            Status::Unavailable,
            Status::IoError,
            Status::Uncertain
        ]
    ]);
    assert_eq!(
        names,
        json!([
            ["build", "run"],
            ["simulated", "reviewed_fixture", "isolated"],
            ["not_started", "confirmed", "unknown"],
            [
                "exit",
                "signal",
                "timeout",
                "resource_limit",
                "output_limit",
                "cancelled",
                "unavailable",
                "io_error",
                "uncertain"
            ]
        ])
    );
    assert_eq!(STREAM_CAP, 65_536);
}
