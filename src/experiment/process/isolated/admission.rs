//! Checks made before any workload is launched, and the reasons they refuse.

use std::num::NonZeroU64;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde::Deserialize;
use thiserror::Error;

use super::Control;
use super::policy::CEILINGS;
use super::record::{Limits, STREAM_CAP, Status};

/// The interface version this runner implements.
pub(super) const RUNNER: &str = "tho-isolated-1";
pub(super) const MAX_SOURCE: usize = 64 * 1024;
pub(super) const MAX_INPUT: usize = 1024 * 1024;
const MAX_ATTEMPT: usize = 128;
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(super) enum Refusal {
    #[error("cancelled before launch")]
    Cancelled,
    #[error("the deadline passed before launch")]
    Deadline,
    #[error("cleanup of attempt {0} is unknown")]
    Blocked(String),
    #[error("the {0} bytes do not match their digest")]
    Digest(&'static str),
    #[error("the {0} is too large")]
    Size(&'static str),
    #[error("the source is not UTF-8")]
    Encoding,
    #[error("the source is not a reviewed fixture")]
    Unreviewed,
    #[error("the pinned {0} is not the one installed here")]
    Stale(&'static str),
    #[error("the {0} changed after it was identified")]
    Changed(&'static str),
    #[error("the artifact handle belongs to {0}")]
    Handle(&'static str),
    #[error("unsupported limit: {0}")]
    Limit(&'static str),
    #[error("the {0} limit is above the policy ceiling")]
    Ceiling(&'static str),
    #[error("isolation is unavailable: {0}")]
    Enforcement(String),
    #[error("cannot prepare the launch: {0}")]
    Host(String),
}

impl Refusal {
    /// How the record names a phase that never launched its workload.
    pub fn status(&self) -> Status {
        match self {
            Self::Cancelled => Status::Cancelled,
            Self::Deadline => Status::Timeout,
            _ => Status::Unavailable,
        }
    }
}

/// A request without a record. One written under a used ID would contradict
/// the attempt that already has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the attempt ID is empty, too long or already used")]
pub(super) struct InvalidAttempt;

/// The versions the host selected. A record repeats them even on refusal.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pins {
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
}

impl Pins {
    pub fn check(&self, installed: &Self) -> Result<(), Refusal> {
        for (name, pinned, actual) in [
            ("runner", &self.runner, &installed.runner),
            ("toolchain", &self.toolchain, &installed.toolchain),
            ("policy", &self.policy, &installed.policy),
        ] {
            if pinned != actual {
                return Err(Refusal::Stale(name));
            }
        }

        Ok(())
    }
}

pub(super) fn attempt(id: &str) -> Result<(), InvalidAttempt> {
    if id.is_empty() || id.len() > MAX_ATTEMPT {
        return Err(InvalidAttempt);
    }

    Ok(())
}

/// Neither cancelled nor out of time.
pub(super) fn live(control: &Control<'_>) -> Result<(), Refusal> {
    if control.cancel.load(Ordering::Relaxed) {
        Err(Refusal::Cancelled)
    } else if Instant::now() >= control.deadline {
        Err(Refusal::Deadline)
    } else {
        Ok(())
    }
}

/// Narrow a request to what will be enforced. Never widens a limit.
pub(super) fn effective(limits: &Limits, control: &Control<'_>) -> Result<Limits, Refusal> {
    // Both phases run one process at a time and the kernel denies any other.
    // Enforcing that under a larger number would misstate the policy.
    if limits.processes != NonZeroU64::MIN {
        return Err(Refusal::Limit("exactly one process is enforceable"));
    }

    let asked = [
        limits.wall_ms,
        limits.cpu_ms,
        limits.memory_bytes,
        limits.scratch_bytes,
    ];

    for ((name, most), asked) in CEILINGS.into_iter().zip(asked) {
        if asked.get() > most {
            return Err(Refusal::Ceiling(name));
        }
    }

    let memory = NonZeroU64::new(limits.memory_bytes.get() / MIB * MIB)
        .ok_or(Refusal::Limit("memory is enforced in whole MiB"))?;
    let left = control.deadline.saturating_duration_since(Instant::now());
    let left = u64::try_from(left.as_millis()).unwrap_or(u64::MAX);
    let wall = limits.wall_ms.get().min(left);
    let cap =
        |limit: NonZeroU64| NonZeroU64::new(STREAM_CAP).map_or(limit, |ceiling| limit.min(ceiling));

    Ok(Limits {
        wall_ms: NonZeroU64::new(wall).ok_or(Refusal::Deadline)?,
        memory_bytes: memory,
        stdout_bytes: cap(limits.stdout_bytes),
        stderr_bytes: cap(limits.stderr_bytes),
        ..*limits
    })
}

pub(super) fn wall(limits: &Limits) -> Duration {
    Duration::from_millis(limits.wall_ms.get())
}
