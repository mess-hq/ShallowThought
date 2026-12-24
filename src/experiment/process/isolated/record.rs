//! Execution record v1. The checker owns every verdict, so this side only
//! writes down what was launched, what came back and whether it all stopped.
//! Streams stay raw bytes. Diagnostics belong in [`super::evidence`].

use std::num::NonZeroU64;

use serde::Serialize;

/// No stream keeps more than this, whatever its own limit allows.
pub(super) const STREAM_CAP: u64 = 65_536;

const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    Build,
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    Simulated,
    ReviewedFixture,
    Isolated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    Exit,
    Signal,
    Timeout,
    ResourceLimit,
    OutputLimit,
    Cancelled,
    Unavailable,
    IoError,
    Uncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Cleanup {
    NotStarted,
    Confirmed,
    Unknown,
}

/// What the host allowed for one whole phase, descendants included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Limits {
    pub wall_ms: NonZeroU64,
    pub cpu_ms: NonZeroU64,
    pub memory_bytes: NonZeroU64,
    pub scratch_bytes: NonZeroU64,
    pub processes: NonZeroU64,
    pub stdout_bytes: NonZeroU64,
    pub stderr_bytes: NonZeroU64,
}

/// Which bytes and pinned versions a record speaks for.
#[derive(Clone, Debug)]
pub(super) struct Subject {
    pub phase: Phase,
    pub mode: Mode,
    pub attempt: String,
    pub source_sha256: String,
    pub artifact_sha256: Option<String>,
    pub input_sha256: Option<String>,
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
    pub limits: Limits,
}

/// What happened, without any reading of the captured streams.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Observation {
    pub status: Status,
    pub code: Option<i32>,
    pub cleanup: Cleanup,
    pub truncated: bool,
    pub elapsed_ms: u64,
    pub cpu_ms: Option<u64>,
    pub peak_bytes: Option<u64>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Observation {
    /// Nothing of the caller's was launched.
    pub fn refused(status: Status) -> Self {
        Self {
            status,
            code: None,
            cleanup: Cleanup::NotStarted,
            truncated: false,
            elapsed_ms: 0,
            cpu_ms: None,
            peak_bytes: None,
            stdout: vec![],
            stderr: vec![],
        }
    }

    /// The only outcome that yields an artifact, or admits stdout to the checker.
    pub fn clean(&self) -> bool {
        self.status == Status::Exit
            && self.code == Some(0)
            && self.cleanup == Cleanup::Confirmed
            && !self.truncated
    }
}

// Declaration order is the producer order of the shared contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Record {
    version: u32,
    pub phase: Phase,
    pub mode: Mode,
    pub attempt: String,
    pub source_sha256: String,
    pub artifact_sha256: Option<String>,
    pub input_sha256: Option<String>,
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
    pub limits: Limits,
    pub status: Status,
    pub code: Option<i32>,
    pub cleanup: Cleanup,
    pub truncated: bool,
    pub elapsed_ms: u64,
    pub cpu_ms: Option<u64>,
    pub peak_bytes: Option<u64>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Record {
    pub fn new(subject: Subject, observed: Observation) -> Self {
        Self {
            version: VERSION,
            phase: subject.phase,
            mode: subject.mode,
            attempt: subject.attempt,
            source_sha256: subject.source_sha256,
            artifact_sha256: subject.artifact_sha256,
            input_sha256: subject.input_sha256,
            runner: subject.runner,
            toolchain: subject.toolchain,
            policy: subject.policy,
            limits: subject.limits,
            status: observed.status,
            code: observed.code,
            cleanup: observed.cleanup,
            truncated: observed.truncated,
            elapsed_ms: observed.elapsed_ms,
            cpu_ms: observed.cpu_ms,
            peak_bytes: observed.peak_bytes,
            stdout: observed.stdout,
            stderr: observed.stderr,
        }
    }

    /// One compact JSON object without a final newline.
    pub fn encode(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }
}
