//! Controlled observations exercise the entire workflow without a local
//! evaluator, toolchain, shell or provider.

mod interruptions;
mod portable;
mod st1g;
mod verification;
pub(super) use interruptions::{checkpoint, double, interrupt_draft_write};

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::process::Status;
use super::*;

const CONTRACT: &str = r#"{
    "version":1, "baseline":"reference", "evaluator":"check",
    "cases":[
        {"name":"order", "input":[3,1,3,2], "expected":[3,1,2]},
        {"name":"nil", "input":null, "expected":null},
        {"name":"empty", "input":[], "expected":[]}
    ],
    "workload":{"iterations":1}
}"#;
const CORRECT: &str = r#"[
    {"name":"order","actual":[3,1,2],"after":[3,1,3,2]},
    {"name":"nil","actual":null,"after":null},
    {"name":"empty","actual":[],"after":[]}
]"#;

struct Fixture {
    root: TempDir,
    submission: PathBuf,
    out: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempdir().unwrap();
        let src = root.path().join("source");
        fs::create_dir(&src).unwrap();

        for (name, contents) in [
            (
                "proposal.json",
                r#"{"claim":"preserves order","candidate":"impl"}"#,
            ),
            ("contract.json", CONTRACT),
            ("reference", "original"),
            ("check", "trusted evaluator"),
            ("evaluate.sh", "not executable"),
            ("impl", "optimized"),
        ] {
            fs::write(src.join(name), contents).unwrap();
        }

        let out = root.path().join("result");
        Self {
            root,
            submission: src.join("proposal.json"),
            out,
        }
    }

    fn run(&self, response: impl FnMut(&Inputs, Step) -> Capture) -> Result<String, Error> {
        run_with(&self.submission, &self.out, "test build", response)
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.out.join(name)).unwrap()
    }

    fn record(&self) -> Value {
        serde_json::from_str(&self.file("record.json")).unwrap()
    }

    fn replace_record(&self, record: &Value) {
        self.reseal(&serde_json::to_string_pretty(record).unwrap());
    }

    fn reseal(&self, record: &str) {
        fs::write(
            self.out.join("record.sha256"),
            bundle::record_checksum(record.as_bytes()),
        )
        .unwrap();
        fs::write(self.out.join("record.json"), record).unwrap();
    }
}

fn success(output: &str) -> Capture {
    Capture {
        status: Status::Exit(0),
        stdout: output.as_bytes().into(),
        stderr: vec![],
    }
}

fn passing(_: &Inputs, step: Step) -> Capture {
    match step {
        Step::Version => success("test evaluator v1\n"),
        Step::Baseline | Step::Candidate => success(CORRECT),
        Step::BaselineTime => success(r#"{"nanoseconds":50}"#),
        // A slower candidate still passes correctness.
        Step::CandidateTime => success(r#"{"nanoseconds":70}"#),
        Step::FollowUpBaseline
        | Step::FollowUpCandidate
        | Step::ChallengeBaseline
        | Step::ChallengeCandidate
        | Step::ReopenBaseline
        | Step::ReopenCandidate => panic!("unexpected follow-up"),
    }
}

fn rejecting(inputs: &Inputs, step: Step) -> Capture {
    match step {
        Step::Candidate => success(&CORRECT.replace("[3,1,2]", "[1,2,3]")),
        Step::CandidateTime | Step::BaselineTime => panic!("timed a rejection"),
        _ => passing(inputs, step),
    }
}

// Edit the text. Parsing it into a map would already drop one of the values.
fn repeat_key(json: &str, map: &str, entry: &str) -> String {
    let (before, after) = json.split_once(map).unwrap();
    assert!(!after.contains(map), "ambiguous {map}");
    format!("{before}{map}{entry},{after}")
}

fn refuse_before_execution(bundle: &Path) -> String {
    replay_with(bundle, |_, _| panic!("executed unverified bundle"))
        .unwrap_err()
        .to_string()
}

#[test]
fn freezes_bytes_before_any_evaluation_and_never_overwrites() {
    let f = Fixture::new();
    let source = f.root.path().join("source/impl");
    let summary = f
        .run(|inputs, step| {
            if step == Step::Version {
                fs::write(&source, "changed").unwrap();
            }

            assert_eq!(inputs.candidate, b"optimized");
            assert!(!f.out.exists());
            passing(inputs, step)
        })
        .unwrap();
    assert!(summary.contains("PASSED"));
    assert!(summary.contains("50 ns") && summary.contains("70 ns"));
    assert_eq!(f.file("candidate"), "optimized");
    assert_eq!(
        fs::metadata(&f.out).unwrap().permissions().mode() & 0o077,
        0
    );
    assert_eq!(fs::read_to_string(source).unwrap(), "changed");
    assert_eq!(f.file("candidate.stdout"), CORRECT);
    assert_eq!(f.record()["verdict"], "passed");
    assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 5);
    assert!(f.run(|_, _| panic!("reused output")).is_err());
    assert_eq!(f.file("candidate"), "optimized");
}

#[test]
fn rejects_from_observations_and_skips_both_timings() {
    let f = Fixture::new();
    let summary = f.run(rejecting).unwrap();
    assert_eq!(
        summary,
        "REJECTED\ncase      order\ninput     [3, 1, 3, 2]\nexpected  [3, 1, 2]\nactual    [1, 2, 3]\ntiming    skipped"
    );
    assert!(f.file("report.txt").starts_with(&summary));
    assert!(f.file("report.txt").contains("preserves order"));
    assert_eq!(f.record()["verdict"], "rejected");
    assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 3);
    assert!(!f.out.join("baseline-time.stdout").exists());
    assert!(!f.out.join("candidate-time.stdout").exists());
}

#[test]
fn input_mutation_and_nil_versus_empty_are_observable() {
    for (before, after, message) in [
        ("[3,1,3,2]", "[1,2,3,3]", "input mutated to [1, 2, 3, 3]"),
        (
            r#""actual":null"#,
            r#""actual":[]"#,
            "expected  null\nactual    []",
        ),
        (
            r#""actual":[]"#,
            r#""actual":null"#,
            "expected  []\nactual    null",
        ),
    ] {
        let f = Fixture::new();
        let summary = f
            .run(|inputs, step| {
                if step == Step::Candidate {
                    success(&CORRECT.replace(before, after))
                } else {
                    passing(inputs, step)
                }
            })
            .unwrap();
        assert!(
            summary.starts_with("REJECTED") && summary.contains(message),
            "{summary}"
        );
    }
}

#[test]
fn bad_reference_stops_before_the_submission() {
    let f = Fixture::new();
    let error = f
        .run(|inputs, step| match step {
            Step::Version => passing(inputs, step),
            Step::Baseline => rejecting(inputs, Step::Candidate),
            _ => panic!("baseline was invalid"),
        })
        .unwrap_err();
    assert!(error.to_string().contains("invalid baseline"));
    assert_eq!(f.record()["verdict"], "unresolved");
    assert!(!f.out.join("candidate.stdout").exists());
    assert!(refuse_before_execution(&f.out).contains("invalid baseline"));
}

#[test]
fn infrastructure_failures_preserve_raw_diagnostics_without_retry() {
    for (status, reason) in [
        (Status::Exit(7), "exit 7"),
        (Status::Signal(9), "signal 9"),
        (Status::Timeout, "timeout"),
        (Status::OutputLimit, "output limit"),
        (Status::Cancelled, "cancelled"),
        (Status::Io("failed to start".into()), "failed to start"),
    ] {
        let f = Fixture::new();
        let error = f
            .run(|inputs, step| {
                let mut capture = rejecting(inputs, step);

                if step == Step::Candidate {
                    capture.status = status.clone();
                    capture.stderr = b"tool diagnostic\n".into();
                }

                capture
            })
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("UNRESOLVED") && error.contains(reason),
            "{error}"
        );
        assert!(error.contains("tool diagnostic"));
        assert_eq!(f.file("candidate.stderr"), "tool diagnostic\n");
        assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 3);
        assert_eq!(f.record()["verdict"], "unresolved");
        assert!(refuse_before_execution(&f.out).contains(reason));
    }
}

#[test]
fn verification_shows_an_older_raw_diagnostic_without_terminal_controls() {
    let f = Fixture::new();
    f.run(|inputs, step| match step {
        Step::Candidate => Capture {
            status: Status::Exit(3),
            stdout: vec![],
            stderr: "\u{1b}[2J\tline\r\n\"C:\\é\" \u{202e}".into(),
        },
        _ => passing(inputs, step),
    })
    .unwrap_err();
    // The saved v1 bytes are fixed. Only the display may change.
    assert!(
        f.file("report.txt")
            .contains("\u{1b}[2J\tline\r\n\"C:\\é\" \u{202e}")
    );
    let shown = verify(&f.out, false).unwrap();
    verification::check_views(&f.out);
    assert!(
        shown.contains("\\u{1b}[2J\tline\\r\n\"C:\\é\" \\u{202e}"),
        "{shown}"
    );
}

#[test]
fn malformed_output_is_never_a_counterexample() {
    let row = r#"{"name":"order","actual":[3,1,2],"after":[3,1,3,2]}"#;
    let positional = CORRECT.replace(row, r#"["order",[3,1,2],[3,1,3,2]]"#);
    for (target, bytes) in [
        (Step::Version, String::new()),
        (Step::Baseline, "not JSON".into()),
        (Step::Baseline, positional.clone()),
        (Step::Candidate, positional),
        (
            Step::Candidate,
            CORRECT.replace(row, r#"["order",[3,1,3,2],[3,1,2]]"#),
        ),
        (Step::Candidate, row.into()),
        (
            Step::Candidate,
            CORRECT.replace(r#""actual":null"#, r#""actual":null,"actual":null"#),
        ),
        (
            Step::Candidate,
            CORRECT.replace(r#""after":null"#, r#""after":null,"extra":1"#),
        ),
        (
            Step::Candidate,
            r#"[{"name":"order","actual":[],"after":[]}]"#.into(),
        ),
        (Step::Candidate, CORRECT.replace("empty", "nil")),
        (Step::Candidate, CORRECT.replace(r#""actual":null,"#, "")),
        (
            Step::Candidate,
            CORRECT.replace(r#""after":null"#, r#""after":false"#),
        ),
        (Step::Candidate, CORRECT.replace("[3,1,2]", "[1.5]")),
        (Step::Candidate, format!("{CORRECT} extra")),
        (Step::BaselineTime, r#"{"nanoseconds":-1}"#.into()),
        (Step::BaselineTime, "[500]".into()),
        (Step::CandidateTime, "[500]".into()),
        (
            Step::CandidateTime,
            r#"{"nanoseconds":1,"nanoseconds":1}"#.into(),
        ),
        (Step::CandidateTime, r#"{"nanoseconds":1,"extra":1}"#.into()),
        (Step::CandidateTime, "{}".into()),
    ] {
        let f = Fixture::new();
        let mut stopped = false;
        let error = f
            .run(|inputs, step| {
                assert!(!stopped, "continued after {target:?}");
                if step == target {
                    stopped = true;
                    success(&bytes)
                } else {
                    passing(inputs, step)
                }
            })
            .unwrap_err();
        let reason = format!("malformed {} output", target.name());
        assert!(
            matches!(error, Error::Unresolved(_)) && error.to_string().contains(&reason),
            "{error}"
        );
        assert_eq!(f.record()["verdict"], "unresolved");
        assert_eq!(f.file(&format!("{}.stdout", target.name())), bytes);
        assert!(refuse_before_execution(&f.out).contains(&reason));
    }
}

#[test]
fn replay_rechecks_named_fields_even_when_checksums_and_values_match() {
    for (index, bytes) in [
        (
            2,
            CORRECT.replace(
                r#"{"name":"nil","actual":null,"after":null}"#,
                r#"["nil",null,null]"#,
            ),
        ),
        (4, "[70]".into()),
    ] {
        let f = Fixture::new();
        f.run(passing).unwrap();
        let mut record = f.record();
        let attempt = &mut record["attempts"][index];
        let name = format!("{}.stdout", attempt["step"].as_str().unwrap());
        fs::write(f.out.join(name), &bytes).unwrap();
        let checksum = bundle::record_checksum(bytes.as_bytes());
        attempt["stdout_sha256"] = json!(checksum.split_whitespace().next().unwrap());
        f.replace_record(&record);
        Saved::open(&f.out).unwrap();
        refuse_before_execution(&f.out);
    }
}

#[test]
fn an_input_digest_cannot_be_repeated_in_any_version() {
    let f = Fixture::new();
    f.run(passing).unwrap();
    let record = f.file("record.json");
    assert_eq!(f.record()["version"], 1);
    f.reseal(&repeat_key(
        &record,
        r#""input_sha256": {"#,
        r#""baseline": "changed""#,
    ));

    for error in [
        verify(&f.out, true).unwrap_err().to_string(),
        refuse_before_execution(&f.out),
    ] {
        assert!(error.contains("repeated key"), "{error}");
    }

    f.reseal(&record);
    verify(&f.out, true).unwrap();
}

fn run_large_claim(claim: String, fail: bool) {
    let f = Fixture::new();
    let submission = json!({"candidate":"impl", "claim": claim}).to_string();
    assert!(submission.len() <= 1024 * 1024);
    fs::write(&f.submission, &submission).unwrap();
    let diagnostic = "界".repeat(20_000);
    let result = f.run(|inputs, step| {
        if fail && step == Step::Baseline {
            return Capture {
                status: Status::Exit(42),
                stdout: b"partial result".into(),
                stderr: diagnostic.as_bytes().into(),
            };
        }

        passing(inputs, step)
    });

    if fail {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("baseline failed (exit 42)"), "{error}");
        assert_eq!(f.file("baseline.stderr"), diagnostic);
        assert_eq!(f.file("baseline.stdout"), "partial result");
        assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 2);
        assert_eq!(f.record()["verdict"], "unresolved");
        assert!(refuse_before_execution(&f.out).contains("exit 42"));
    } else {
        assert!(result.unwrap().starts_with("PASSED"));
        assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 5);
        assert_eq!(f.record()["verdict"], "passed");
        assert!(
            replay_with(&f.out, passing)
                .unwrap()
                .contains("REPLAY AGREES")
        );
    }

    assert_eq!(f.file("submission.json"), submission);
    let report = f.file("report.txt");
    assert!(report.len() <= 1024 * 1024);
    assert!(report.starts_with(if fail {
        "UNRESOLVED — baseline failed (exit 42)"
    } else {
        "PASSED"
    }));
    let (_, claim) = report.split_once("Submitted claim: ").unwrap();
    let (preview, _) = claim
        .split_once("… [truncated, see full claim in submission.json]")
        .unwrap();
    assert!(preview.starts_with('"') && preview.ends_with('"') && preview.len() <= 4096);
}

#[test]
fn near_limit_claim_preserves_passing_evidence() {
    run_large_claim("x".repeat(1_048_400), false);
}

#[test]
fn near_limit_claim_preserves_tool_failure() {
    run_large_claim("x".repeat(1_048_400), true);
}

#[test]
fn claim_preview_accounts_for_escaping_and_multibyte_characters() {
    run_large_claim(
        format!("x{}{}", "界".repeat(2000), "\u{200b}".repeat(150_000)),
        false,
    );
}

#[test]
fn exact_limit_report_keeps_the_full_v1_claim() {
    let small = Fixture::new();
    small.run(passing).unwrap();
    let original = small.file("report.txt");
    let padding = "x".repeat(1024 * 1024 - original.len());
    let claim = format!("preserves order{padding}");
    let f = Fixture::new();
    fs::write(
        &f.submission,
        json!({"candidate":"impl","claim":claim}).to_string(),
    )
    .unwrap();
    f.run(passing).unwrap();
    assert_eq!(
        f.file("report.txt"),
        original.replace("preserves order", &claim)
    );
    replay_with(&f.out, passing).unwrap();
}

#[test]
fn oversized_baseline_detail_cannot_prevent_publication() {
    let f = Fixture::new();
    let contract = CONTRACT.replace("[3,1,2]", &format!("[{}1]", "1,".repeat(360_000)));
    fs::write(f.submission.with_file_name("contract.json"), &contract).unwrap();
    let error = f.run(passing).unwrap_err().to_string();
    assert!(error.starts_with("UNRESOLVED — invalid baseline"));
    let report = f.file("report.txt");
    assert!(report.starts_with("UNRESOLVED — invalid baseline"));
    assert!(report.len() <= 1024 * 1024 && report.contains("contract.json"));
    assert_eq!(f.file("contract.json"), contract);
    assert!(refuse_before_execution(&f.out).contains("invalid baseline"));
}

#[test]
fn replay_survives_cleanup_and_agrees_across_readers_without_timing() {
    for reject in [false, true] {
        let f = Fixture::new();
        let respond = if reject { rejecting } else { passing };
        f.run(respond).unwrap();
        let moved = tempdir().unwrap();

        for file in fs::read_dir(&f.out).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), moved.path().join(file.file_name())).unwrap();
        }

        f.root.close().unwrap();
        let replay = || {
            let mut steps = vec![];
            let text = replay_with(moved.path(), |inputs, step| {
                steps.push(step);
                assert_eq!(inputs.candidate, b"optimized");

                if step == Step::Version {
                    return success("test evaluator v2");
                }

                respond(inputs, step)
            })
            .unwrap();
            assert_eq!(steps, [Step::Version, Step::Baseline, Step::Candidate]);
            assert!(text.contains("REPLAY AGREES"));
            assert!(text.contains(if reject { "REJECTED" } else { "PASSED" }));
            text
        };
        let serial = replay();
        std::thread::scope(|scope| {
            let readers: Vec<_> = (0..4).map(|_| scope.spawn(replay)).collect();
            for reader in readers {
                assert_eq!(serial, reader.join().unwrap());
            }
        });
    }
}

#[test]
fn compares_all_observations_even_when_the_first_failure_is_unchanged() {
    let f = Fixture::new();
    f.run(rejecting).unwrap();
    let changed = replay_with(&f.out, passing).unwrap_err();
    assert!(matches!(changed, Error::Disagreement(_)));
    let error = replay_with(&f.out, |inputs, step| {
        let mut capture = rejecting(inputs, step);

        if step == Step::Candidate {
            let text = String::from_utf8(capture.stdout).unwrap();
            capture.stdout = text.replace(r#""actual":null"#, r#""actual":[]"#).into();
        }

        capture
    })
    .unwrap_err();
    assert!(error.to_string().contains("case      nil"), "{error}");
    let failed = replay_with(&f.out, |_, _| success("")).unwrap_err();
    assert!(matches!(failed, Error::Unresolved(_)));
    assert!(replay_with(&f.out, rejecting).is_ok());
}

#[test]
fn corruption_or_loss_of_any_required_file_blocks_execution() {
    let f = Fixture::new();
    f.run(passing).unwrap();

    for file in fs::read_dir(&f.out).unwrap() {
        let path = file.unwrap().path();
        let original = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        refuse_before_execution(&f.out);
        fs::write(&path, b"changed").unwrap();
        refuse_before_execution(&f.out);
        fs::write(&path, original).unwrap();
    }

    assert!(replay_with(&f.out, passing).is_ok());
}

#[test]
fn checksums_do_not_substitute_for_recomputation_or_authorize_commands() {
    let f = Fixture::new();
    f.run(rejecting).unwrap();
    let original = f.record();
    let mut record = original.clone();
    record["verdict"] = json!("passed");
    f.replace_record(&record);
    assert!(refuse_before_execution(&f.out).contains("verdict"));
    let mut record = original.clone();
    record["attempts"][1]["command"][0] = json!("other-program");
    f.replace_record(&record);
    assert!(refuse_before_execution(&f.out).contains("unexpected command"));
    let mut record = original.clone();
    record["attempts"].as_array_mut().unwrap().swap(1, 2);
    f.replace_record(&record);
    assert!(refuse_before_execution(&f.out).contains("sequence"));
    let mut record = original.clone();
    record["attempts"].as_array_mut().unwrap().pop();
    f.replace_record(&record);
    assert!(refuse_before_execution(&f.out).contains("sequence"));
    let mut record = original;
    record["version"] = json!(2);
    f.replace_record(&record);
    assert!(refuse_before_execution(&f.out).contains("unsupported"));
}

#[test]
fn a_partial_write_or_concurrent_destination_never_replaces_a_result() {
    let f = Fixture::new();
    let experiment = Experiment::load(&f.submission, false).unwrap();
    let staging = bundle::Bundle::new(&experiment.inputs, "test", None);
    assert!(!f.out.exists());
    let failure = f.run(|inputs, step| {
        if step == Step::Version {
            fs::create_dir(&f.out).unwrap();
        }

        passing(inputs, step)
    });
    assert!(failure.is_err());
    // Exercise the final no-replace rename even if the competitor appeared
    // too late for the driver's destination check.
    assert!(staging.publish(f.root.path(), &f.out).is_err());
    assert_eq!(fs::read_dir(&f.out).unwrap().count(), 0);
    refuse_before_execution(&f.out);
}

#[test]
fn submission_cannot_supply_checks_or_select_a_path_outside_the_fixture() {
    let f = Fixture::new();
    for proposal in [
        json!({"candidate":"impl","claim":"x","evaluator":"other"}),
        json!({"candidate":"impl","claim":"x","command":"other"}),
        json!({"candidate":"../reference","claim":"x"}),
        json!({"candidate":"impl","claim":" "}),
    ] {
        fs::write(&f.submission, proposal.to_string()).unwrap();
        assert!(f.run(|_, _| panic!("ran an invalid proposal")).is_err());
        assert!(!f.out.exists());
    }
}

#[test]
fn refuses_symlink_even_to_an_exact_copy() {
    let f = Fixture::new();
    f.run(passing).unwrap();
    let candidate = f.out.join("candidate");
    fs::remove_file(&candidate).unwrap();
    std::os::unix::fs::symlink(f.root.path().join("source/impl"), candidate).unwrap();
    assert!(refuse_before_execution(&f.out).contains("candidate"));
}

#[test]
fn validates_contract_version_and_coverage_before_execution() {
    let f = Fixture::new();
    for content in [
        CONTRACT.replace("version\":1", "version\":2"),
        CONTRACT.replace("empty", "nil"),
        CONTRACT.replace("\"expected\":null", "\"wrong\":null"),
    ] {
        fs::write(f.root.path().join("source/contract.json"), content).unwrap();
        assert!(f.run(|_, _| panic!("ran an invalid contract")).is_err());
        assert!(!f.out.exists());
    }
}
