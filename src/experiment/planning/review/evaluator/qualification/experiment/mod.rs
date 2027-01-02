//! One approval of tested bytes and a separate grant for a bounded experiment.
//! Cold verification takes only the private journal. It never resolves a tool.

mod client;
mod collector;
mod evidence;
mod job;
mod journal;
pub(in super::super) mod poll;
mod preview;
mod progress;
mod protocol;
mod tested;
#[cfg(test)]
mod tests;

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::{
    Basis, Digests, Error, Failure, Mode, Result, Review, SWEEP, Signals, controls, digest, events,
    go, hash, planning, replay, storage, store,
};
use crate::experiment::planning::{experiment_busy, hex, invalid, review::slot_free};
use collector::Plan;
pub(in super::super) use collector::Setup;
#[cfg(test)]
pub(in super::super) use collector::{Collect, Scan};
use evidence::Run;
use journal::History;
use tested::Tested;

#[cfg(test)]
pub(in super::super) use client::choose;
pub(in crate::experiment::planning) use client::{Action as Next, Readiness, advance};
pub(in crate::experiment::planning) use job::Job;
pub(crate) use preview::Confirmation;
#[cfg(test)]
pub(in crate::experiment) use preview::Inspection;
pub(in crate::experiment) use preview::Preview;
pub(in crate::experiment::planning) use progress::{Comparison, Qualification, Settlement};

pub(in crate::experiment::planning) struct Holder {
    pub draft: String,
    cancellable: bool,
}

impl Holder {
    pub fn message(&self) -> String {
        experiment_busy(&self.draft, self.cancellable)
    }
}

impl History {
    fn holder(&self, home: &Path, expected: Option<(&str, &str)>) -> Option<Holder> {
        use crate::experiment::{service, session::drafts};
        let run = self.active()?;
        let draft = drafts::draft_id(&run.tested().basis.source.draft)?;

        if expected.is_some_and(|pair| pair != (run.id(), draft)) {
            return None;
        }

        Some(Holder {
            draft: draft.into(),
            cancellable: run.cancellable()
                && matches!(service::owner_absent(home), Ok(false))
                && !service::owner_replaced(home, &run.owner),
        })
    }
}

impl Review {
    pub(in crate::experiment::planning) fn read_experiments(&mut self, db: &Connection) {
        let Ok(history) = History::read(db) else {
            self.preparations.experiment_summary = Some(
                "HOLD · Cannot verify experiment history. Preserve the private evidence.".into(),
            );
            return;
        };

        for (link, sha) in &history.links {
            let tested = link.entry.tested();

            if tested.basis.source.proposal != self.id() {
                continue;
            }

            let standing = if history.current(tested) {
                "Current binding"
            } else {
                "Historical"
            };

            let status = match &link.entry {
                journal::Entry::Reviewed { .. } => "human review accepted",
                journal::Entry::Experiment(run) if run.held() => {
                    self.preparations.active_experiment =
                        run.cancellable().then(|| run.id().to_owned());
                    "experiment unsettled"
                }
                journal::Entry::Experiment(_) => "experiment settled",
            };

            let line = format!(
                "{standing} · draft {} · {status} · {sha} · See the evidence view",
                tested.number
            );
            self.preparations.experiment_summary = Some(line.clone());
            self.preparations.experiments.insert(tested.number, line);
        }
    }

    pub fn inspect_experiment(
        &self,
        db: &Connection,
        raw: bool,
        pin: Option<&str>,
    ) -> std::result::Result<String, Error> {
        evidence::inspect(db, self.id(), raw, pin).map_err(|e| invalid(&refusal(e)))
    }

    #[cfg(test)]
    pub fn experiment_evidence(&self, home: &Path, raw: bool) -> String {
        evidence::read(home, self.id(), raw, None).unwrap_or_else(refusal)
    }

    #[cfg(test)]
    pub fn verify_experiment(&self, home: &Path, pin: &str) -> String {
        evidence::read(home, self.id(), false, Some(pin)).unwrap_or_else(refusal)
    }
}

// Job::now closes the grant on clock failure by recording the maximum
// offset. That stop is authoritative, but the offset is not a measurement.
fn measured_us(at: u64) -> Option<u64> {
    (at != u64::MAX).then_some(at)
}

fn ensure(ok: bool, reason: &'static str) -> Result<()> {
    ok.then_some(()).ok_or(Failure::Experiment(reason))
}

fn refusal(error: Failure) -> String {
    match error {
        Failure::Experiment(_)
        | Failure::QualificationRequired
        | Failure::Blocked(_)
        | Failure::ReadOnlyJournal => error.to_string(),
        _ => "Cannot verify the private journal, authority or setup. Preserve the evidence.".into(),
    }
}

/// Discovery can race admission or lose its reply. Keep the original
/// uncertainty and name only a holder verified from a fresh local snapshot.
pub(in crate::experiment) fn with_hold(home: &Path, mut reason: String) -> String {
    if let Some(hint) = active_hint(home, None) {
        reason.push('\n');
        reason.push_str(&hint);
    }

    reason
}

pub(in crate::experiment::planning) fn active_hint(
    home: &Path,
    expected: Option<(&str, &str)>,
) -> Option<String> {
    use crate::experiment::session::Drafts;
    let mut db = Drafts::new(home.into()).inspection().ok()??;
    let tx = db.transaction().ok()?;
    let history = History::read(&tx).ok()?;
    Some(history.holder(home, expected)?.message())
}

pub(in crate::experiment::planning) fn held_draft(db: &Connection) -> Option<String> {
    let history = History::read(db).ok()?;
    Some(history.active()?.tested().basis.source.draft.clone())
}

pub(in crate::experiment) fn held(db: &Connection) -> std::result::Result<bool, Error> {
    History::read(db)
        .map(|history| history.active().is_some())
        .map_err(|_| invalid("cannot verify the experiment journal"))
}

/// Only the exclusive owner calls this, before accepting new work.
pub(in crate::experiment::planning) fn recover(
    db: &mut Connection,
) -> std::result::Result<(), Error> {
    job::recover(db).map_err(|_| {
        invalid("unsettled experiment. Preserve private evidence and inspect experiment evidence")
    })
}
