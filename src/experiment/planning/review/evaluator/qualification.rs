//! The only common inputs are the private assignment and a host capability.
//! A scripted program roster exists solely in the legacy simulation tests.

pub(super) mod budget;
pub(in crate::experiment) mod experiment;
mod history;
mod job;
mod screen;

pub(in crate::experiment::planning) use job::Job;
pub(in crate::experiment) use screen::Preview;
pub(crate) use terms::Confirmation;

pub(super) mod owner;
pub(super) mod replay;
pub(super) mod storage;
pub(super) mod terms;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use self::budget::Stdout;
pub(super) use super::assignment::Obstacle;
use super::{Basis, Error, Record, Review, assignment::Verified, record::Digests};
use crate::experiment::{
    controls::{self, Pins},
    execution::Mode,
    planning::{digest, hash, journal as planning, review::journal as events},
    process::{go, sample_time},
    reviewed_controls::{POLL, SWEEP},
    store,
};

pub(super) type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error(transparent)]
    Blocked(#[from] Obstacle),
    #[error("Experiment on hold · {0}")]
    Experiment(&'static str),
    #[error("Experiment on hold · a completed qualification is required first")]
    QualificationRequired,
    #[error("qualification refused · {0}")]
    Refused(&'static str),
    #[error(
        "The draft journal is read-only. Use the writable private THO_HOME on the reviewed target"
    )]
    ReadOnlyJournal,
    #[cfg(test)]
    #[error("owner lost")]
    Interrupted,
    #[error(transparent)]
    Guard(#[from] go::Error),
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
        let program = host.select(record, target.draft, policy)?;
        let cases = verified.entry.checks.cases.len();
        let stdout = Stdout::fit(verified.entry.reply_bytes, &policy.pins, cases)?;

        Ok(Selection {
            record,
            draft: target.draft,
            verified,
            #[cfg(test)]
            host,
            program,
            policy,
            cases,
            stdout,
        })
    }
}

pub(super) struct Selection<'a> {
    record: &'a Record,
    draft: &'a Digests,
    verified: &'a Verified,
    #[cfg(test)]
    host: &'a Association,
    program: &'a str,
    policy: &'a Policy,
    cases: usize,
    stdout: Stdout,
}

/// The service supplies this binding independently of the submitted terms.
pub(super) struct Association {
    pub proposal: String,
    pub preparation: String,
    #[cfg(test)]
    pub program: Option<Program>,
    #[cfg(test)]
    pub reverse: bool,
    pub policy: Option<Policy>,
}

impl Association {
    fn select(
        &self,
        record: &Record,
        draft: &Digests,
        policy: &Policy,
    ) -> std::result::Result<&str, Obstacle> {
        #[cfg(test)]
        if policy.boundary.is_none() {
            return self.script(record, draft).ok_or(Obstacle::Unscripted);
        }

        let _ = (draft, policy);

        if self.proposal != record.basis.source.proposal || self.preparation != record.inputs.id {
            return Err(Obstacle::Replaced);
        }

        if !record
            .inputs
            .binding
            .as_ref()
            .is_some_and(|binding| binding.executable())
        {
            return Err(Obstacle::Unsupported);
        }

        Ok("saved-draft")
    }

    #[cfg(test)]
    fn script(&self, record: &Record, draft: &Digests) -> Option<&str> {
        let program = self.program.as_ref()?;
        (self.proposal == record.basis.source.proposal
            && self.preparation == record.inputs.id
            && program.sha256 == draft.source_sha256)
            .then_some(&program.name)
    }
}

/// Only the host can supply the name and digest as one roster entry.
#[cfg(test)]
pub(super) struct Program {
    name: String,
    sha256: String,
}

#[cfg(test)]
impl Program {
    pub fn pinned(name: String, sha256: String) -> Self {
        Self { name, sha256 }
    }
}

pub(super) type Installation =
    fn(&std::path::Path) -> std::result::Result<go::Selection, &'static str>;

pub(super) struct Policy {
    installation: Installation,
    pub pins: Pins,
    pub target: &'static str,
    pub deadline_ms: u64,
    boundary: Option<terms::Boundary>,
    home: std::path::PathBuf,
    #[cfg(test)]
    enabled: AtomicBool,
}

impl Policy {
    pub(super) fn installed(
        home: &std::path::Path,
        issued_ms: u64,
        issued_tick: u64,
        selection: go::Selection,
        installation: Installation,
    ) -> Result<Self> {
        Ok(Self {
            installation,
            pins: selection.pins(Mode::Isolated)?,
            target: go::TARGET,
            deadline_ms: issued_ms
                .checked_add(go::WINDOW_MS)
                .ok_or(Failure::Refused("invalid deadline"))?,
            boundary: Some(terms::Boundary {
                selection,
                issued_ms,
                issued_tick,
                starts: 19,
            }),
            home: home.into(),
            #[cfg(test)]
            enabled: AtomicBool::new(true),
        })
    }

    #[cfg(test)]
    pub fn simulated(pins: Pins, target: &'static str, deadline_ms: u64) -> Self {
        Self {
            installation: go::reviewed,
            pins,
            target,
            deadline_ms,
            boundary: None,
            home: Default::default(),
            enabled: AtomicBool::new(true),
        }
    }

    #[cfg(test)]
    pub fn revoke(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    fn available(&self) -> bool {
        #[cfg(test)]
        if self.pins.mode == Mode::Simulated {
            return self.enabled.load(Ordering::SeqCst) && !self.target.is_empty();
        }

        self.boundary.as_ref().is_some_and(|b| {
            self.pins.mode == Mode::Isolated
                && (self.installation)(&self.home).is_ok_and(|s| s == b.selection)
        })
    }
}

/// The owner supplies the clock and cancellation, never the terminal or a receipt.
#[derive(Default)]
pub(super) struct Signals {
    start: Option<Instant>,
    pub ms: AtomicU64,
    pub cancelled: AtomicBool,
}

impl Signals {
    pub(super) fn system() -> Result<Self> {
        let (wall, start) = sample_time(store::now_ms, Instant::now);
        Ok(Self {
            start: Some(start),
            ms: AtomicU64::new(wall?),
            cancelled: AtomicBool::new(false),
        })
    }

    fn elapsed_us(&self, mode: Mode, origin: go::Origin) -> Option<u64> {
        if mode == Mode::Isolated {
            origin.elapsed().ok()
        } else {
            self.now().checked_sub(origin.issued_ms)?.checked_mul(1000)
        }
    }

    fn now(&self) -> u64 {
        let base = self.ms.load(Ordering::SeqCst);
        let Some(start) = self.start else {
            return base;
        };
        let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
        base.saturating_add(elapsed)
            .max(store::now_ms().unwrap_or(u64::MAX))
    }

    #[cfg(test)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}

/// Called only by the home owner between service jobs. Never dispatch on recovery.
pub(in crate::experiment::planning) fn reconcile(
    db: &mut rusqlite::Connection,
) -> std::result::Result<(), Error> {
    experiment::recover(db)?;
    owner::recover(db).map_err(|_| super::invalid("cannot verify the qualification journal"))?;

    if storage::held(db)? {
        return Err(super::invalid(
            "unsettled qualification. Preserve the private evidence and see the checks view",
        ));
    }

    Ok(())
}

fn require(condition: bool, reason: &'static str) -> Result<()> {
    condition.then_some(()).ok_or(Failure::Refused(reason))
}
