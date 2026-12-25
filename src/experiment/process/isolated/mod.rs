//! Build one reviewed Go program and run it on separate inputs, confined by
//! the host kernel. Each phase yields an [execution record](Record) of what
//! was launched, what came back and whether all of it stopped. The checker
//! that reads the record owns the verdict.
//!
//! Only tests reach this module for now. A caller must hold a [`Runner`], and
//! that runner builds nothing outside its list of reviewed sources.

mod admission;
mod artifact;
mod backend;
mod confine;
mod phase;
mod policy;
mod runner;
mod scratch;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod seatbelt;
mod streams;
mod supervise;
mod toolchain;

use std::io;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use admission::Pins;
use artifact::Artifact;

use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Limits, Record};

/// The host's say over a phase while it runs.
struct Control<'a> {
    cancel: &'a AtomicBool,
    /// Shared upper bound, whatever the phase's own wall limit allows.
    deadline: Instant,
}

struct BuildRequest<'a> {
    attempt: &'a str,
    source: &'a [u8],
    source_sha256: &'a str,
    pins: &'a Pins,
    limits: Limits,
}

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

#[derive(Debug)]
struct Built {
    record: Record,
    evidence: Diagnostics,
    /// Present only after a clean success.
    artifact: Option<Artifact>,
}

#[derive(Debug)]
struct Ran {
    record: Record,
    evidence: Diagnostics,
}

/// The cause of an I/O error without the path some libraries wrap around it.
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
