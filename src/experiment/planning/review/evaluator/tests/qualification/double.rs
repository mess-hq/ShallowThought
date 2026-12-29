//! Fixed synthetic observations, written independently of the checker.
//! No suite, answer, case name, program text or historical recording is
//! available to dispatch. Each receipt uses the admitted phase limits.

pub(super) mod sweep;

use std::num::NonZeroU64;

use crate::experiment::{
    bundle::digest,
    controls::{Pins, Request},
    execution::{Cleanup, Limits, Mode, Observation, Phase, Record, Status, Subject},
};

const PAIR: &str = "5dc74beb5b8bbdaaa59fcf2da724cff28a4c9104b5789e1dcb62bcdaa53328b7";
const SINGLE: &str = "f4623c5e426d171b6d7a4b65ecaf80dc6060dc7316788e6fa62ef7bdc8d6237d";
const ENDS: &str = "16c8e7212b763cccbf8a012e968689ca1f261f8088d39625f57cc70742f2b6fa";
const EMPTY: &str = "9ee3f995a71f374bd49a0d0d5135cefd80ee672d6f410861e59cbc916459578a";
const ABSENT: &str = "53e363b7c8c6c02ca7666576e7af5b13ac5b46a5bd227401eb8f1b8159aed808";

#[derive(Clone, Copy, Debug)]
pub(super) enum Fault {
    MissingArtifact,
    WrongArtifact,
    WrongInput,
    WrongGrant,
    Truncated,
    Counters { cpu_ms: u64, peak_bytes: u64 },
}

type RunScript = dyn Fn(usize, &str, &mut Record) + Send;

/// This log counts dispatches independently of intents and receipts.
pub(super) struct Double {
    pub calls: Vec<String>,
    pub last: Option<Vec<u8>>,
    pub timeout: Option<usize>,
    pub uncertain: Option<usize>,
    pub fault: Option<(usize, Fault)>,
    pub on_run: Box<RunScript>,
    corrected: String,
    other: String,
    response: fn(&str, bool) -> Vec<u8>,
    artifact: Option<String>,
}

impl Double {
    pub fn new(corrected: String, other: String, response: fn(&str, bool) -> Vec<u8>) -> Self {
        assert_ne!(corrected, other);
        Self {
            calls: vec![],
            last: None,
            timeout: None,
            uncertain: None,
            fault: None,
            on_run: Box::new(|_, _, _| {}),
            corrected,
            other,
            response,
            artifact: None,
        }
    }

    pub fn dispatch(
        &mut self,
        pins: &Pins,
        request: Request<'_>,
        input: Option<&str>,
    ) -> (Vec<u8>, u64) {
        let timeout = self.timeout == Some(self.calls.len());
        let uncertain = self.uncertain == Some(self.calls.len());
        self.calls.push(request.attempt.into());
        let other = request.source_sha256 == self.other;
        assert!(other || request.source_sha256 == self.corrected);

        if input.is_none() {
            self.artifact = Some(digest(
                format!("simulation {} {}", request.attempt, request.source_sha256).as_bytes(),
            ));
        }

        let artifact = self.artifact.clone().unwrap();

        let (phase, limits, stdout) = match input {
            None => {
                assert_eq!((request.input_sha256, request.artifact), (None, None));
                (Phase::Build, pins.build, vec![])
            }
            Some(record) => {
                let sha = digest(record.as_bytes());
                assert_eq!(request.input_sha256, Some(sha.as_str()));
                assert_eq!(request.artifact, Some(artifact.as_str()));
                (Phase::Run, pins.run, (self.response)(&sha, other))
            }
        };

        let subject = Subject {
            phase,
            mode: pins.mode,
            attempt: request.attempt.into(),
            source_sha256: request.source_sha256.into(),
            artifact_sha256: (input.is_some() || !(timeout || uncertain)).then_some(artifact),
            input_sha256: request.input_sha256.map(str::to_owned),
            runner: pins.runner.clone(),
            toolchain: pins.toolchain.clone(),
            policy: pins.policy.clone(),
            limits,
        };
        let elapsed_ms = if timeout { limits.wall_ms.get() } else { 5 };
        let observation = Observation {
            status: if uncertain {
                Status::Uncertain
            } else if timeout {
                Status::Timeout
            } else {
                Status::Exit
            },
            code: (!(timeout || uncertain)).then_some(0),
            cleanup: if uncertain {
                Cleanup::Unknown
            } else {
                Cleanup::Confirmed
            },
            truncated: false,
            elapsed_ms,
            cpu_ms: None,
            peak_bytes: None,
            // Even a plausible full response cannot overcome a timeout.
            stdout,
            stderr: vec![],
        };
        let mut record = Record::new(subject, observation);

        if let Some(input) = input {
            (self.on_run)(self.calls.len() - 1, input, &mut record);
        }

        if let Some((position, fault)) = self.fault
            && self.calls.len() == position + 1
        {
            match fault {
                Fault::MissingArtifact => record.artifact_sha256 = None,
                Fault::WrongArtifact => record.artifact_sha256 = Some(digest(b"other build")),
                Fault::WrongInput => record.input_sha256 = Some(digest(b"other input")),
                Fault::WrongGrant => record.attempt = "other-qualification-2".into(),
                Fault::Truncated => record.truncated = true,
                Fault::Counters { cpu_ms, peak_bytes } => {
                    record.elapsed_ms = record.elapsed_ms.max(cpu_ms);
                    record.cpu_ms = Some(cpu_ms);
                    record.peak_bytes = Some(peak_bytes);
                }
            }
        }

        let bytes = record.encode().unwrap();
        self.last = Some(bytes.clone());
        (bytes, record.elapsed_ms)
    }
}

pub(super) fn pins() -> Pins {
    let n = |value| NonZeroU64::new(value).unwrap();
    let run = Limits {
        wall_ms: n(1_000),
        cpu_ms: n(500),
        memory_bytes: n(67_108_864),
        scratch_bytes: n(1_048_576),
        processes: n(1),
        stdout_bytes: n(4096),
        stderr_bytes: n(4096),
    };
    Pins {
        mode: Mode::Simulated,
        runner: "simulated-qualification-v1".into(),
        policy: "records-only-v1".into(),
        toolchain: "none-simulated-v1".into(),
        build: Limits {
            wall_ms: n(2_000),
            ..run
        },
        run,
    }
}

pub(super) fn reversal(input: &str, endpoints: bool) -> Vec<u8> {
    let states = match input {
        PAIR => ["holds", "fails", "fails"],
        SINGLE => ["holds", "holds", "blocked"],
        ENDS if endpoints => ["holds", "fails", "fails"],
        ENDS => ["fails", "blocked", "blocked"],
        EMPTY | ABSENT => ["blocked"; 3],
        _ => panic!("unexpected simulated input"),
    };

    let citations = if input == ABSENT {
        vec!["o2"]
    } else {
        vec!["o1", "o2"]
    };

    let checks = ["reversal_valid", "first_item_preserved", "universal_claim"]
        .into_iter()
        .zip(states)
        .map(|(name, state)| {
            serde_json::json!({
                "name":name, "state":state, "observations":citations
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({"version":1, "checks":checks})).unwrap()
}
