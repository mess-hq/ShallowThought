//! Everything here runs offline on both platforms. [`double`] drives the real
//! runner with shell scripts and isolates nothing. The confined build and run
//! live in [`demonstration`] and need an explicit opt-in.

mod bounds;
mod conformance;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod demonstration;
mod double;
mod exchange;
mod lifetime;
mod pins;
mod refusals;

use std::num::NonZeroU64;

use crate::experiment::execution::{Cleanup, Limits, Record, Status};

const CLEAN: (Status, Option<u32>, Cleanup) = (Status::Exit, Some(0), Cleanup::Confirmed);

fn at_least_one(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

/// Generous limits for scripts that should finish on their own.
fn limits() -> Limits {
    Limits {
        wall_ms: at_least_one(30_000),
        cpu_ms: at_least_one(10_000),
        memory_bytes: at_least_one(64 << 20),
        scratch_bytes: at_least_one(1 << 20),
        processes: NonZeroU64::MIN,
        stdout_bytes: at_least_one(4096),
        stderr_bytes: at_least_one(4096),
    }
}

/// The status, code and cleanup of a record in one comparable value.
fn ending(record: &Record) -> (Status, Option<u32>, Cleanup) {
    (record.status, record.code, record.cleanup)
}
