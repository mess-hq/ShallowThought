//! Execution record v1, written and read. Fields keep the order in which
//! they are declared here. Streams stay raw bytes and unknowns stay null.

use std::num::NonZeroU64;

use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

use crate::experiment::evaluate::Object;

/// No stream keeps more than this, whatever its own limit allows.
pub(in crate::experiment) const STREAM_CAP: u64 = 65_536;

const VERSION: u32 = 1;
const MAX_ATTEMPT: usize = 128;

/// Why bytes are no record of this version. A host may still refuse one that
/// passes, because it speaks for another attempt or another policy.
#[derive(Debug, Error)]
pub(in crate::experiment) enum Invalid {
    #[error(transparent)]
    Data(#[from] serde_json::Error),
    #[error("unsupported execution record version")]
    Version,
    #[error("oversized capture")]
    Oversized,
    #[error("inconsistent execution record")]
    Contradiction,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Phase {
    Build,
    Run,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Mode {
    Simulated,
    ReviewedFixture,
    Isolated,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Status {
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

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Cleanup {
    NotStarted,
    Confirmed,
    Unknown,
}

/// What the host allowed for one whole phase, descendants included.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Limits {
    pub wall_ms: NonZeroU64,
    pub cpu_ms: NonZeroU64,
    pub memory_bytes: NonZeroU64,
    pub scratch_bytes: NonZeroU64,
    pub processes: NonZeroU64,
    pub stdout_bytes: NonZeroU64,
    pub stderr_bytes: NonZeroU64,
}

impl Limits {
    fn each(&self) -> [NonZeroU64; 7] {
        [
            self.wall_ms,
            self.cpu_ms,
            self.memory_bytes,
            self.scratch_bytes,
            self.processes,
            self.stdout_bytes,
            self.stderr_bytes,
        ]
    }

    /// A host may hold a program to less than it was asked for, never to more.
    pub fn within(&self, asked: &Self) -> bool {
        self.each()
            .iter()
            .zip(asked.each())
            .all(|(held, asked)| *held <= asked)
    }

    /// Whether both streams could be kept under these limits. A full one may
    /// be complete, and a truncated one is held to the same number.
    pub fn fit(&self, stdout: &[u8], stderr: &[u8]) -> bool {
        [(stdout, self.stdout_bytes), (stderr, self.stderr_bytes)]
            .iter()
            .all(|(kept, limit)| {
                u64::try_from(kept.len()).is_ok_and(|n| n <= limit.get().min(STREAM_CAP))
            })
    }
}

/// Which bytes and pinned versions a record speaks for.
#[derive(Clone, Debug)]
pub(in crate::experiment) struct Subject {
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
pub(in crate::experiment) struct Observation {
    pub status: Status,
    /// See [`number`] for what an operating system reports.
    pub code: Option<u32>,
    pub cleanup: Cleanup,
    pub truncated: bool,
    pub elapsed_ms: u64,
    pub cpu_ms: Option<u64>,
    pub peak_bytes: Option<u64>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[cfg(test)]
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

    pub fn clean(&self) -> bool {
        clean(self.status, self.code, self.cleanup, self.truncated)
    }
}

/// Nullable fields have an explicit deserializer so a missing key is an
/// error even when the value would have been null.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Record {
    version: u32,
    #[serde(deserialize_with = "literal")]
    pub phase: Phase,
    #[serde(deserialize_with = "literal")]
    pub mode: Mode,
    pub attempt: String,
    pub source_sha256: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub artifact_sha256: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub input_sha256: Option<String>,
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
    #[serde(deserialize_with = "named")]
    pub limits: Limits,
    #[serde(deserialize_with = "literal")]
    pub status: Status,
    #[serde(deserialize_with = "Option::deserialize")]
    pub code: Option<u32>,
    #[serde(deserialize_with = "literal")]
    pub cleanup: Cleanup,
    pub truncated: bool,
    pub elapsed_ms: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub cpu_ms: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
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

    /// Read exactly one record that does not contradict itself.
    pub fn decode(bytes: &[u8]) -> Result<Self, Invalid> {
        let Object(record) = serde_json::from_slice::<Object<Self>>(bytes)?;

        if record.version != VERSION {
            Err(Invalid::Version)
        } else if !record.limits.fit(&record.stdout, &record.stderr) {
            Err(Invalid::Oversized)
        } else if !record.valid_status() || !record.valid_digests() {
            Err(Invalid::Contradiction)
        } else {
            Ok(record)
        }
    }

    pub fn clean(&self) -> bool {
        clean(self.status, self.code, self.cleanup, self.truncated)
    }

    fn valid_status(&self) -> bool {
        if self.code.is_some() != matches!(self.status, Status::Exit | Status::Signal)
            || (self.cleanup == Cleanup::Unknown) != (self.status == Status::Uncertain)
        {
            return false;
        }

        match self.status {
            Status::Exit => self.cleanup == Cleanup::Confirmed,
            Status::Signal => self.cleanup == Cleanup::Confirmed && self.code != Some(0),
            Status::Unavailable => self.cleanup == Cleanup::NotStarted,
            Status::OutputLimit => self.cleanup == Cleanup::Confirmed && self.truncated,
            Status::ResourceLimit => self.cleanup == Cleanup::Confirmed,
            _ => true,
        }
    }

    fn valid_digests(&self) -> bool {
        let artifact = self.artifact_sha256.as_deref();
        let input = self.input_sha256.as_deref();
        valid_hash(&self.source_sha256)
            && artifact.is_none_or(valid_hash)
            && input.is_none_or(valid_hash)
            && match self.phase {
                Phase::Build => input.is_none() && artifact.is_some() == self.clean(),
                Phase::Run => input.is_some() && artifact.is_some(),
            }
    }
}

/// The wire form of an exit code or signal. Systems report both as signed
/// integers. `None` is a value that no program can end with, so a host has
/// to say that the ending was unreadable and never invent another.
#[cfg(test)]
pub(in crate::experiment) fn number(status: Status, reported: i32) -> Option<u32> {
    u32::try_from(reported)
        .ok()
        .filter(|&number| status != Status::Signal || number != 0)
}

/// One attempt has one record, so its name has to be usable as a key.
pub(in crate::experiment) fn valid_attempt(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ATTEMPT
}

pub(in crate::experiment) fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Ordinarily a unit variant also admits {"exit":null}. The wire type is a string.
pub(in crate::experiment) fn literal<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    let name = String::deserialize(de)?;
    T::deserialize(serde::de::value::StringDeserializer::new(name))
}

/// The only outcome that yields an artifact or admits stdout to a verdict.
pub(in crate::experiment) fn clean(
    status: Status,
    code: Option<u32>,
    cleanup: Cleanup,
    truncated: bool,
) -> bool {
    status == Status::Exit && code == Some(0) && cleanup == Cleanup::Confirmed && !truncated
}

// A derived struct also admits its fields by position.
fn named<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Object::deserialize(de).map(|Object(value)| value)
}
