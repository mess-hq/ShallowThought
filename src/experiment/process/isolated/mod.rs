//! Build one reviewed Go program and run it on separate inputs, confined by
//! the host kernel. Each phase yields an [execution record](Record) of what
//! was launched, what came back and whether all of it stopped. The checker
//! that reads the record owns the verdict.
//!
//! The release shares the Go artifact, capture and Linux guard with
//! the fixed observations. The Seatbelt rehearsal remains test only.

pub(in crate::experiment) mod go;

#[cfg(test)]
mod admission;
#[cfg(any(test, target_os = "linux"))]
mod artifact;
#[cfg(test)]
mod backend;
#[cfg(any(test, target_os = "linux"))]
mod confine;
#[cfg(test)]
mod phase;
#[cfg(test)]
mod policy;
#[cfg(test)]
mod runner;
#[cfg(test)]
mod scratch;
#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod seatbelt;
#[cfg(any(test, target_os = "linux"))]
mod streams;
#[cfg(test)]
mod supervise;
mod toolchain;

#[cfg(test)]
use std::io;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
#[cfg(test)]
use std::time::Instant;

#[cfg(test)]
use admission::Pins;
#[cfg(test)]
use artifact::Artifact;

#[cfg(test)]
use crate::experiment::execution::diagnostics::Diagnostics;
#[cfg(test)]
use crate::experiment::execution::{Limits, Record};

/// The host's say over a phase while it runs.
#[cfg(test)]
struct Control<'a> {
    cancel: &'a AtomicBool,
    /// Shared upper bound, whatever the phase's own wall limit allows.
    deadline: Instant,
}

#[cfg(test)]
struct BuildRequest<'a> {
    attempt: &'a str,
    source: &'a [u8],
    source_sha256: &'a str,
    pins: &'a Pins,
    limits: Limits,
}

#[cfg(test)]
struct RunRequest<'a> {
    attempt: &'a str,
    artifact: &'a Artifact,
    /// The build the host means, named independently of the handle.
    build: &'a str,
    source_sha256: &'a str,
    artifact_sha256: &'a str,
    input: &'a [u8],
    input_sha256: &'a str,
    pins: &'a Pins,
    limits: Limits,
}

#[cfg(test)]
#[derive(Debug)]
struct Built {
    record: Record,
    evidence: Diagnostics,
    /// Present only after a clean success.
    artifact: Option<Artifact>,
}

#[cfg(test)]
#[derive(Debug)]
struct Ran {
    record: Record,
    evidence: Diagnostics,
}

/// The cause of an I/O error without the path some libraries wrap around it.
#[cfg(test)]
fn describe(error: &io::Error) -> String {
    match (error.raw_os_error(), error.kind()) {
        (Some(code), _) => io::Error::from_raw_os_error(code).to_string(),
        // Written in this module or by the standard library, without paths.
        (None, io::ErrorKind::Other) => error.to_string(),
        (None, kind) => kind.to_string(),
    }
}

#[cfg(test)]
mod tests;
