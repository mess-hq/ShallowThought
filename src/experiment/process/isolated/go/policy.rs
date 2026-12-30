//! The runner and guard are two invocations of the same executable.
//! A reviewed report binds that exact image and the tool inventory to
//! one installation. The report never authorizes a submission.

use std::num::NonZeroU64;

use super::super::toolchain;
use super::{Applied, Budget, Result, digest, ensure};
use crate::experiment::{
    controls::Pins,
    execution::{Limits, Mode, valid_hash},
};
use serde::{Deserialize, Serialize};

pub(in crate::experiment) const TARGET: &str = "Linux ARM64 · private THO_HOME";
pub(in crate::experiment) const WINDOW_MS: u64 = 720_000;
pub(super) const RELEASE: &str = "go1.27.4-linux-arm64";
pub(super) const RUNNER: &str = "tho-linux-arm64-qualification-1";

/// Keep the larger elapsed time. CLOCK_BOOTTIME includes suspend on
/// Linux and UTC cannot grant extra time when it is set back.
#[derive(Clone, Copy)]
pub(in crate::experiment) struct Origin {
    pub issued_ms: u64,
    pub issued_tick: u64,
}

impl Origin {
    pub fn at(self, ms: u64, tick: u64) -> Result<u64> {
        let elapsed = tick
            .checked_sub(self.issued_tick)
            .ok_or(super::Error::Lost)?;
        let unix = ms.checked_sub(self.issued_ms).ok_or(super::Error::Lost)?;
        Ok(elapsed.max(unix.saturating_mul(1000)))
    }

    pub fn elapsed(self) -> Result<u64> {
        let unix = crate::experiment::store::now_ms().map_err(|_| super::Error::Lost)?;
        self.at(unix, super::tick_us())
    }
}

// Instant starts after the grant offset is sampled. A scheduling pause
// between the two reads or a suspend can leave that local clock behind.
#[cfg(any(test, target_os = "linux"))]
pub(super) fn phase_elapsed(
    local: std::time::Duration,
    clock: Option<(Origin, u64)>,
    read: impl FnOnce(Origin) -> Result<u64>,
) -> Result<std::time::Duration> {
    let Some((origin, since)) = clock else {
        return Ok(local);
    };
    let elapsed = read(origin)?.checked_sub(since).ok_or(super::Error::Lost)?;
    Ok(local.max(std::time::Duration::from_micros(elapsed)))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Policy {
    pub boundary: String,
    pub compile: Vec<String>,
    pub link: Vec<String>,
    pub environment: Vec<String>,
    pub build: Limits,
    pub run: Limits,
    pub outer_ms: u64,
    pub headroom: u64,
    pub tasks: u64,
    pub cpu_max: String,
    pub tick_us: u64,
    pub inodes: u64,
    pub page_bytes: u64,
    pub swap: u64,
}

impl Policy {
    pub fn proposed() -> Self {
        Self {
            boundary: "linux-arm64-private-root-thread-filter-v1".into(),
            compile: toolchain::confined_args(toolchain::COMPILE),
            link: toolchain::confined_args(toolchain::LINK),
            environment: super::recipe::ENV.map(|(k, v)| format!("{k}={v}")).into(),
            build: limits(60_000, 30_000, 1 << 30, 32 << 20, 4096),
            run: limits(30_000, 500, 64 << 20, 4096, 256),
            outer_ms: WINDOW_MS,
            headroom: 2 << 30,
            tasks: 32,
            cpu_max: "100000 100000".into(),
            tick_us: 5_000,
            inodes: 32,
            page_bytes: 4096,
            swap: 0,
        }
    }

    pub fn budget(&self, build: bool, since_us: u64) -> Budget {
        let limits = if build { self.build } else { self.run };
        Budget {
            limits,
            wall_us: (limits.wall_ms.get() * 1000)
                .min((self.outer_ms * 1000).saturating_sub(since_us)),
            tasks: self.tasks,
        }
    }

    #[cfg(any(test, target_os = "linux"))]
    pub fn begin_phase(
        &self,
        build: bool,
        window_ms: u64,
        elapsed: impl FnOnce() -> Result<u64>,
        instant: impl FnOnce() -> std::time::Instant,
    ) -> Result<(u64, std::time::Instant, Budget)> {
        // The absolute grant clock still includes the pause at every reading.
        let (since, origin) = crate::experiment::process::sample_time(elapsed, instant);
        let since = since?;
        let budget = self.budget_until(build, since, window_ms)?;
        Ok((since, origin, budget))
    }

    /// An experiment may have less time than the installation ceiling.
    /// Use the same effective allowance at dispatch and on a cold read.
    pub fn budget_until(&self, build: bool, since_us: u64, window_ms: u64) -> Result<Budget> {
        ensure((1..=self.outer_ms).contains(&window_ms) && since_us < window_ms * 1000)?;
        let mut budget = self.budget(build, since_us);
        budget.wall_us = budget.wall_us.min(window_ms * 1000 - since_us);
        Ok(budget)
    }

    pub fn applied(&self, limits: &Limits) -> Applied {
        Applied {
            memory_max: limits.memory_bytes.get(),
            swap_max: self.swap,
            pids_max: self.tasks,
            cpu_max: self.cpu_max.clone(),
            tmpfs_bytes: limits.scratch_bytes.get(),
            tmpfs_inodes: self.inodes,
        }
    }
}

fn limits(wall: u64, cpu: u64, memory: u64, scratch: u64, stderr: u64) -> Limits {
    let nonzero = |n| NonZeroU64::new(n).unwrap_or(NonZeroU64::MIN);
    Limits {
        wall_ms: nonzero(wall),
        cpu_ms: nonzero(cpu),
        memory_bytes: nonzero(memory),
        scratch_bytes: nonzero(scratch),
        processes: NonZeroU64::MIN,
        stdout_bytes: nonzero(4096),
        stderr_bytes: nonzero(stderr),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Candidate {
    pub target: String,
    pub revision: String,
    pub executable_sha256: String,
    pub kernel: String,
    pub instance_sha256: String,
    pub toolchain: String,
    pub compiler_sha256: String,
    pub linker_sha256: String,
    pub imports_sha256: String,
    pub distribution_sha256: String,
    pub helpers_sha256: String,
    pub policy: Policy,
}

impl Candidate {
    pub fn verify(&self) -> Result<()> {
        ensure(
            self.target == TARGET
                && self.policy == Policy::proposed()
                && self.revision.len() == 40
                && self.revision.bytes().all(|b| b.is_ascii_hexdigit())
                && (1..=128).contains(&self.kernel.len())
                && self
                    .kernel
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                && self
                    .toolchain
                    .strip_prefix(RELEASE)
                    .and_then(|s| s.strip_prefix("+sha256."))
                    .is_some_and(valid_hash)
                && [
                    &self.executable_sha256,
                    &self.instance_sha256,
                    &self.compiler_sha256,
                    &self.linker_sha256,
                    &self.imports_sha256,
                    &self.distribution_sha256,
                    &self.helpers_sha256,
                ]
                .into_iter()
                .all(|s| valid_hash(s)),
        )
    }

    pub fn sha256(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(self)?))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Selection {
    pub candidate: Candidate,
    pub report_sha256: String,
}

impl Selection {
    pub fn pins(&self, mode: Mode) -> Result<Pins> {
        let c = &self.candidate;
        c.verify()?;
        ensure(valid_hash(&self.report_sha256))?;
        Ok(Pins {
            mode,
            runner: format!("{RUNNER}+sha256.{}", c.executable_sha256),
            policy: format!("linux-go-qualification-v1+sha256.{}", c.sha256()?),
            toolchain: c.toolchain.clone(),
            build: c.policy.build,
            run: c.policy.run,
        })
    }
}
