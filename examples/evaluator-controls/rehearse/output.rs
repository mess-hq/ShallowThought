//! Translate the local fixture supervisor's observations into the shared
//! wire shape. Only the host knows which attempt these streams belong to.

use super::{Cleanup, Pins, Request, Result, Status, process};
use crate::experiment::controls::{Phase, Record};
use crate::experiment::evaluate::Object;

pub(super) struct Lost {
    pub source: std::io::Error,
    pub partial: Option<process::Capture>,
}

impl From<std::io::Error> for Lost {
    fn from(source: std::io::Error) -> Self {
        Self {
            source,
            partial: None,
        }
    }
}

pub(super) struct Output {
    pub status: Status,
    pub code: Option<u32>,
    pub cleanup: Cleanup,
    pub truncated: bool,
    pub elapsed_ms: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    pub fn captured(done: process::Capture, cleanup: Cleanup) -> Self {
        let (status, code) = match done.status {
            process::Status::Exit(code) => (Status::Exit, Some(code as u32)),
            process::Status::Signal(signal) => (Status::Signal, Some(signal as u32)),
            process::Status::Timeout => (Status::Timeout, None),
            process::Status::Cancelled => (Status::Cancelled, None),
            process::Status::OutputLimit => (Status::OutputLimit, None),
            process::Status::Io(_) => (Status::IoError, None),
        };

        Self {
            status,
            code,
            cleanup,
            truncated: status == Status::OutputLimit,
            elapsed_ms: 0,
            stdout: done.stdout,
            stderr: done.stderr,
        }
    }

    pub fn not_started(status: Status) -> Self {
        Self {
            status,
            code: None,
            cleanup: Cleanup::NotStarted,
            truncated: false,
            elapsed_ms: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }

    pub fn uncertain(partial: Option<process::Capture>) -> Self {
        // A failed private collection may return no streams at all. Empty
        // prefixes then mean zero available bytes, never a known empty answer.
        let (stdout, stderr) = partial.map(|p| (p.stdout, p.stderr)).unwrap_or_default();
        Self {
            status: Status::Uncertain,
            code: None,
            cleanup: Cleanup::Unknown,
            truncated: true,
            elapsed_ms: 0,
            stdout,
            stderr,
        }
    }

    pub fn clean(&self) -> bool {
        self.status == Status::Exit
            && self.code == Some(0)
            && self.cleanup == Cleanup::Confirmed
            && !self.truncated
    }

    pub fn encode(
        self,
        pins: &Pins,
        request: Request<'_>,
        artifact_sha256: Option<String>,
    ) -> Result<Vec<u8>> {
        let (phase, limits) = match request.input_sha256 {
            None => (Phase::Build, &pins.build),
            Some(_) => (Phase::Run, &pins.run),
        };

        let record = Record {
            version: 1,
            phase,
            mode: pins.mode,
            attempt: request.attempt.into(),
            source_sha256: request.source_sha256.into(),
            artifact_sha256,
            input_sha256: request.input_sha256.map(str::to_owned),
            runner: pins.runner.clone(),
            toolchain: pins.toolchain.clone(),
            policy: pins.policy.clone(),
            limits: Object(limits.clone()),
            status: self.status,
            code: self.code,
            cleanup: self.cleanup,
            truncated: self.truncated,
            elapsed_ms: self.elapsed_ms,
            cpu_ms: None,
            peak_bytes: None,
            stdout: self.stdout,
            stderr: self.stderr,
        };
        Ok(serde_json::to_vec(&record)?)
    }
}
