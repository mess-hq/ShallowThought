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
mod evidence;
mod phase;
mod policy;
mod runner;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod seatbelt;
mod streams;
mod supervise;
mod toolchain;

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use admission::Pins;
use artifact::Artifact;
use evidence::Evidence;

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
    evidence: Evidence,
    /// Present only after a clean success.
    artifact: Option<Artifact>,
}

#[derive(Debug)]
struct Ran {
    record: Record,
    evidence: Evidence,
}

#[cfg(test)]
mod tests;
