//! Qualification starts at a verified preparation, never at the author's
//! claim or a previous grant. The released reader has neither a private
//! assignment nor an execution capability. Only tests can supply both.

pub(super) mod owner;
pub(super) mod replay;
pub(super) mod storage;
pub(super) mod terms;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::{Basis, Error, Record, Review, basis::Loss, record::Digests};
use crate::experiment::{
    controls::{self, Pins, Suite},
    execution::Mode,
    planning::{digest, hash, journal as planning, review::journal as events},
    reviewed_controls::{Identity, Reviewed},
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

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum Obstacle {
    #[error("The preparation history cannot be verified")]
    Damaged,
    #[error("No saved preparation")]
    Missing,
    #[error("This preparation is unsettled")]
    Unsettled,
    #[error("Historical · {}", .0.describe())]
    Historical(Loss),
    #[error("A newer preparation replaced this one")]
    Replaced,
    #[error("This preparation has no timely, counted evaluator draft")]
    NoDraft,
    #[error("Generated controls are proposals, even after independent review")]
    Generated,
    #[error("The v1 author request did not bind this draft to a public contract")]
    Generic,
    #[error("No reviewed controls match this exact plan")]
    Unmatched,
    #[error("Today's public interface differs from the recorded author contract")]
    Changed,
    #[error("The reviewed public interface cannot be verified")]
    Invalid,
    #[error("No trusted private assignment for this submission")]
    Unassigned,
    #[error("No reviewed execution path for this saved draft")]
    Unavailable,
    #[error("Required names alone need {minimum} bytes of stdout, above the {cap}-byte limit")]
    Output { minimum: u64, cap: u64 },
}

/// A match describes the plan, independently of the draft's eligibility.
pub(super) enum Catalog<'a> {
    Absent,
    Invalid(&'static str),
    Changed(Identity),
    Matched(&'a Reviewed),
}

impl<'a> Catalog<'a> {
    pub fn resolve(record: &Record, entry: Option<&'a Reviewed>) -> Self {
        let Some(entry) = entry else {
            return Self::Absent;
        };

        match entry.verified() {
            Err(reason) => Self::Invalid(reason),
            Ok(active)
                if record
                    .inputs
                    .binding
                    .as_ref()
                    .is_some_and(|old| *old != active) =>
            {
                Self::Changed(active)
            }
            Ok(_) => Self::Matched(entry),
        }
    }
}

pub(super) struct Assessment<'a> {
    pub record: Option<&'a Record>,
    pub catalog: Catalog<'static>,
    pub runner: Option<&'a Policy>,
    pub eligible: std::result::Result<Selection<'a>, Obstacle>,
}

impl Review {
    /// Both readers and grant preparation start here. A numbered lookup
    /// can read a verified prefix but cannot turn it into a current draft.
    pub(super) fn qualification<'a>(
        &'a self,
        number: Option<usize>,
        host: Option<&'a Association>,
    ) -> Assessment<'a> {
        let record = self.preparation(number);
        let catalog = record.map_or(Catalog::Absent, |r| {
            Catalog::resolve(r, self.controls_for(r))
        });
        let runner = host
            .and_then(|h| h.policy.as_ref())
            .filter(|p| p.available());
        let eligible = self.select(record, &catalog, host, runner);
        Assessment {
            record,
            catalog,
            runner,
            eligible,
        }
    }

    fn select<'a>(
        &'a self,
        record: Option<&'a Record>,
        catalog: &Catalog<'_>,
        host: Option<&'a Association>,
        runner: Option<&'a Policy>,
    ) -> std::result::Result<Selection<'a>, Obstacle> {
        if self.preparations.problem.is_some() {
            return Err(Obstacle::Damaged);
        }

        let record = record.ok_or(Obstacle::Missing)?;

        if let Some(loss) = record.basis.loss(self) {
            return Err(Obstacle::Historical(loss));
        }

        if self
            .preparation(None)
            .is_none_or(|r| r.inputs.id != record.inputs.id)
        {
            return Err(Obstacle::Replaced);
        }

        if record.held() {
            return Err(Obstacle::Unsettled);
        }

        if record.inputs.generated.is_some() {
            return Err(Obstacle::Generated);
        }

        let draft = record
            .draft
            .as_ref()
            .filter(|_| record.counted())
            .ok_or(Obstacle::NoDraft)?;
        let binding = record
            .inputs
            .binding
            .as_ref()
            .filter(|_| record.version == 2)
            .ok_or(Obstacle::Generic)?;

        let reviewed = match catalog {
            Catalog::Absent => return Err(Obstacle::Unmatched),
            Catalog::Invalid(_) => return Err(Obstacle::Invalid),
            Catalog::Changed(_) => return Err(Obstacle::Changed),
            Catalog::Matched(entry) => *entry,
        };

        let host = host.ok_or(Obstacle::Unassigned)?;
        let program = host
            .assigned(record, draft, binding, reviewed)
            .ok_or(Obstacle::Unassigned)?;
        let policy = runner.ok_or(Obstacle::Unavailable)?;
        let minimum = controls::stdout_floor(reviewed.public.declaration, &binding.format)
            .map_err(|_| Obstacle::Invalid)?;
        let cap = policy.pins.run.stdout_bytes.get();

        if cap < minimum {
            return Err(Obstacle::Output { minimum, cap });
        }

        Ok(Selection {
            record,
            draft,
            host,
            program,
            policy,
            cases: reviewed.count,
        })
    }
}

pub(super) struct Selection<'a> {
    record: &'a Record,
    draft: &'a Digests,
    host: &'a Association,
    program: &'a str,
    policy: &'a Policy,
    cases: usize,
}

/// The host registers the exact submission independently of the author.
/// Neither this association nor a capability can be decoded from a grant.
pub(super) struct Association {
    pub proposal: String,
    pub preparation: String,
    pub submission: String,
    pub program: Option<Program>,
    pub public: Identity,
    pub suite: Suite,
    pub suite_sha256: &'static str,
    pub reverse: bool,
    pub policy: Option<Policy>,
}

impl Association {
    fn assigned(
        &self,
        record: &Record,
        draft: &Digests,
        binding: &Identity,
        entry: &Reviewed,
    ) -> Option<&str> {
        let program = self.program.as_ref()?;
        let assigned = self.proposal == record.basis.source.proposal
            && self.preparation == record.inputs.id
            && self.submission == draft.submission_sha256
            && program.sha256 == draft.source_sha256
            && self.public == *binding
            && self.suite.plan_sha256() == binding.plan_content_sha256
            && self
                .suite
                .uses(entry.public.declaration, &binding.guide_sha256)
            && self
                .suite
                .sha256()
                .is_ok_and(|sha| sha == self.suite_sha256);
        assigned.then_some(&program.name)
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
