//! Translate the local fixture supervisor's observations into the shared
//! wire shape. Only the host knows which attempt these streams belong to.

use std::io;

use super::{Cleanup, Pins, Request, Result, Status, process};
use crate::experiment::controls::{Delivery, IoCause, IoFailure, Notes};
use crate::experiment::execution::{Observation, Phase, Record, Subject, clean, number};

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
    pub io: Option<IoFailure>,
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
        let mut io = None;

        // A number the record cannot state is an ending nobody could read.
        let mut ended = |status, reported| match number(status, reported) {
            Some(code) => (status, Some(code)),
            None => {
                io = Some(IoFailure::Collect(IoCause::Other));
                (Status::IoError, None)
            }
        };

        let (status, code) = match done.status {
            process::Status::Exit(code) => ended(Status::Exit, code),
            process::Status::Signal(signal) => ended(Status::Signal, signal),
            process::Status::Timeout => (Status::Timeout, None),
            process::Status::Cancelled => (Status::Cancelled, None),
            process::Status::OutputLimit => (Status::OutputLimit, None),
            process::Status::Io(message) => {
                let cause = supervisor_cause(&message);
                io = Some(match cleanup {
                    Cleanup::NotStarted => IoFailure::Launch(cause),
                    _ => IoFailure::Collect(cause),
                });
                (Status::IoError, None)
            }
        };

        Self {
            io,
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
            io: None,
            status,
            code: None,
            cleanup: Cleanup::NotStarted,
            truncated: false,
            elapsed_ms: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }

    pub fn refused(failure: IoFailure) -> Self {
        Self {
            io: Some(failure),
            ..Self::not_started(Status::IoError)
        }
    }

    pub fn uncertain(partial: Option<process::Capture>) -> Self {
        // A failed private collection may return no streams at all. Empty
        // prefixes then mean zero available bytes, never a known empty answer.
        let (stdout, stderr) = partial.map(|p| (p.stdout, p.stderr)).unwrap_or_default();
        Self {
            io: None,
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
        clean(self.status, self.code, self.cleanup, self.truncated)
    }

    pub fn encode(
        self,
        pins: &Pins,
        request: Request<'_>,
        artifact_sha256: Option<String>,
    ) -> Result<Delivery> {
        let (phase, limits) = match request.input_sha256 {
            None => (Phase::Build, pins.build),
            Some(_) => (Phase::Run, pins.run),
        };

        let subject = Subject {
            phase,
            mode: pins.mode,
            attempt: request.attempt.into(),
            source_sha256: request.source_sha256.into(),
            artifact_sha256,
            input_sha256: request.input_sha256.map(str::to_owned),
            runner: pins.runner.clone(),
            toolchain: pins.toolchain.clone(),
            policy: pins.policy.clone(),
            limits,
        };
        let observed = Observation {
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
        Ok(Delivery {
            bytes: Record::new(subject, observed).encode()?,
            notes: Notes {
                io: self.io,
                runner: None,
            },
        })
    }
}

pub(super) fn cause(error: &io::Error) -> IoCause {
    match error.kind() {
        io::ErrorKind::NotFound => IoCause::NotFound,
        io::ErrorKind::PermissionDenied => IoCause::PermissionDenied,
        io::ErrorKind::StorageFull => IoCause::StorageFull,
        io::ErrorKind::ReadOnlyFilesystem => IoCause::ReadOnlyFilesystem,
        _ => error
            .raw_os_error()
            .map(IoCause::Os)
            .unwrap_or(IoCause::Other),
    }
}

// The supervisor has already formatted the error. Only recognize known
// messages and canonical OS errors. Never retain arbitrary diagnostic text.
fn supervisor_cause(message: &str) -> IoCause {
    if message == "incomplete output at process exit" {
        return IoCause::IncompleteOutput;
    }

    let code = message
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once(" (os error "))
        .and_then(|(_, n)| n.parse().ok());

    match code.map(io::Error::from_raw_os_error) {
        Some(error) if error.to_string() == message => cause(&error),
        _ => IoCause::Other,
    }
}
