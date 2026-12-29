//! Assignment depends on the submission and reviewed controls. A grant
//! additionally requires a separate host capability, available only in tests.

pub(super) mod owner;
pub(super) mod replay;
pub(super) mod storage;
pub(super) mod terms;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub(super) use super::assignment::Obstacle;
use super::{Basis, Error, Record, Review, assignment::Verified, record::Digests};
use crate::experiment::{
    controls::{self, Pins},
    execution::Mode,
    planning::{digest, hash, journal as planning, review::journal as events},
};

pub(super) type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error(transparent)]
    Blocked(#[from] Obstacle),
    #[error("qualification refused · {0}")]
    Refused(&'static str),
    #[cfg(test)]
    #[error("owner lost")]
    Interrupted,
    #[error("no receipt")]
    Missing,
    #[error(transparent)]
    Planning(#[from] Error),
    #[error(transparent)]
    Controls(#[from] controls::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
}

impl Review {
    pub(super) fn qualification<'a>(
        &'a self,
        host: Option<&'a Association>,
    ) -> std::result::Result<Selection<'a>, Obstacle> {
        let assessment = self.applicability(None);
        let verified = assessment.assigned()?;
        let target = assessment.target?;
        let record = assessment.record.ok_or(Obstacle::Missing)?;
        let host = host.ok_or(Obstacle::Unavailable)?;
        let policy = host
            .policy
            .as_ref()
            .filter(|p| p.available())
            .ok_or(Obstacle::Unavailable)?;
        let program = host
            .script(record, target.draft)
            .ok_or(Obstacle::Unscripted)?;
        let public = target.interface.original().ok_or(Obstacle::Invalid)?;
        let minimum = controls::stdout_floor(public.declaration, &target.interface.format)
            .map_err(|_| Obstacle::Invalid)?;
        let cap = policy.pins.run.stdout_bytes.get();

        if cap < minimum {
            return Err(Obstacle::Output { minimum, cap });
        }

        Ok(Selection {
            record,
            draft: target.draft,
            verified,
            host,
            program,
            policy,
            cases: verified.entry.checks.cases.len(),
        })
    }
}

pub(super) struct Selection<'a> {
    record: &'a Record,
    draft: &'a Digests,
    verified: &'a Verified,
    host: &'a Association,
    program: &'a str,
    policy: &'a Policy,
    cases: usize,
}

/// The simulator can choose a script for a known source and an order.
/// It cannot choose the public interface, private suite or expected answers.
pub(super) struct Association {
    pub proposal: String,
    pub preparation: String,
    pub program: Option<Program>,
    pub reverse: bool,
    pub policy: Option<Policy>,
}

impl Association {
    fn script(&self, record: &Record, draft: &Digests) -> Option<&str> {
        let program = self.program.as_ref()?;
        (self.proposal == record.basis.source.proposal
            && self.preparation == record.inputs.id
            && program.sha256 == draft.source_sha256)
            .then_some(&program.name)
    }
}

/// Only the host can supply the name and digest as one roster entry.
pub(super) struct Program {
    name: String,
    sha256: String,
}

impl Program {
    #[cfg(test)]
    pub fn pinned(name: String, sha256: String) -> Self {
        Self { name, sha256 }
    }
}

pub(super) struct Policy {
    pub pins: Pins,
    pub target: &'static str,
    pub deadline_ms: u64,
    enabled: AtomicBool,
}

impl Policy {
    #[cfg(test)]
    pub fn simulated(pins: Pins, target: &'static str, deadline_ms: u64) -> Self {
        Self {
            pins,
            target,
            deadline_ms,
            enabled: AtomicBool::new(true),
        }
    }

    #[cfg(test)]
    pub fn revoke(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    fn available(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
            && self.pins.mode == Mode::Simulated
            && !self.target.is_empty()
    }
}

/// The owner supplies the clock and cancellation, never the terminal or a receipt.
#[derive(Default)]
pub(super) struct Signals {
    pub ms: AtomicU64,
    pub cancelled: AtomicBool,
}

impl Signals {
    fn now(&self) -> u64 {
        self.ms.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

fn require(condition: bool, reason: &'static str) -> Result<()> {
    condition.then_some(()).ok_or(Failure::Refused(reason))
}
