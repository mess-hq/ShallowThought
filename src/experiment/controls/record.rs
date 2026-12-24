//! The complete execution record v1. Decode the producer's bytes directly.
//! A record describes one attempt. It never supplies its own trust policy.

use serde::{Deserialize, Deserializer, Serialize};

use super::Error;
use crate::experiment::evaluate::Object;

const MAX_STREAM: u64 = 65_536;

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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct PhaseLimits {
    pub wall_ms: u64,
    pub cpu_ms: u64,
    pub memory_bytes: u64,
    pub scratch_bytes: u64,
    pub processes: u64,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
}

impl PhaseLimits {
    fn positive(&self) -> bool {
        [
            self.wall_ms,
            self.cpu_ms,
            self.memory_bytes,
            self.scratch_bytes,
            self.processes,
            self.stdout_bytes,
            self.stderr_bytes,
        ]
        .into_iter()
        .all(|n| n > 0)
    }
}

/// Selected by the host before the first dispatch, including on refusal.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Pins {
    #[serde(deserialize_with = "literal")]
    pub mode: Mode,
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
    pub build: PhaseLimits,
    pub run: PhaseLimits,
}

impl Pins {
    pub(super) fn check(&self) -> Result<(), Error> {
        if self.runner.is_empty()
            || self.toolchain.is_empty()
            || self.policy.is_empty()
            || !self.build.positive()
            || !self.run.positive()
        {
            return Err(Error::Controls(
                "missing identity or invalid phase limits".into(),
            ));
        }

        Ok(())
    }
}

/// Nullable fields have an explicit deserializer so a missing key is an
/// error even when the value would have been null.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Record {
    pub version: u32,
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
    pub limits: Object<PhaseLimits>,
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
    pub(super) fn read(bytes: &[u8], pins: &Pins) -> Result<Self, Error> {
        let Object(record) = serde_json::from_slice::<Object<Self>>(bytes)?;

        if record.version != 1 {
            return Err(Error::Inconsistent(
                "unsupported execution record version".into(),
            ));
        }

        if record.mode != pins.mode
            || record.runner != pins.runner
            || record.toolchain != pins.toolchain
            || record.policy != pins.policy
        {
            return Err(Error::Inconsistent("mixed execution provenance".into()));
        }

        let limits = match record.phase {
            Phase::Build => &pins.build,
            Phase::Run => &pins.run,
        };

        if record.limits.0 != *limits
            || record.stdout.len() as u64 > limits.stdout_bytes.min(MAX_STREAM)
            || record.stderr.len() as u64 > limits.stderr_bytes.min(MAX_STREAM)
        {
            return Err(Error::Inconsistent(
                "wrong phase limits or oversized capture".into(),
            ));
        }

        if !record.valid_status() || !record.valid_digests() {
            return Err(Error::Inconsistent("inconsistent execution record".into()));
        }

        Ok(record)
    }

    pub fn clean(&self) -> bool {
        self.status == Status::Exit
            && self.code == Some(0)
            && self.cleanup == Cleanup::Confirmed
            && !self.truncated
    }

    pub fn reason(&self) -> String {
        let status = match self.status {
            Status::Exit => "exit",
            Status::Signal => "signal",
            Status::Timeout => "timeout",
            Status::ResourceLimit => "resource_limit",
            Status::OutputLimit => "output_limit",
            Status::Cancelled => "cancelled",
            Status::Unavailable => "unavailable",
            Status::IoError => "io_error",
            Status::Uncertain => "uncertain",
        };

        let code = self.code.map(|n| format!(" {n}")).unwrap_or_default();

        let cleanup = match self.cleanup {
            Cleanup::Confirmed => "confirmed",
            Cleanup::NotStarted => "not_started",
            Cleanup::Unknown => "unknown",
        };

        let cut = if self.truncated { " · truncated" } else { "" };
        format!("{status}{code} · cleanup {cleanup}{cut}")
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

pub(super) fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

// Ordinarily a unit variant also admits {"exit":null}. The wire type is a string.
fn literal<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<T, D::Error> {
    let name = String::deserialize(de)?;
    T::deserialize(serde::de::value::StringDeserializer::new(name))
}
