//! Rebuild an experiment from today's authority and inputs, keeping the
//! original reservation identity and clock. Neither command issues a review.

use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use super::super::{super::basis::Loss, Obstacle};
use super::*;
use crate::experiment::{planning::record::Stop, questions::Problem, reviewed_controls};

pub(in crate::experiment::planning) enum Readiness {
    Unsupported,
    Approval,
    Preparation,
    PreparationStopped(Option<Stop>),
    Assignment,
    Qualification,
    Evaluator(String),
    HumanReview,
    Busy(Option<Holder>),
    Eligible,
}

pub(in crate::experiment::planning) enum Action {
    Disclosed(Value),
    Granted(Box<Confirmation>),
}

impl Review {
    /// Only for a current, supported design. Never resolve a collector or
    /// claim readiness of an installation while looking up an ID.
    pub(in crate::experiment::planning) fn experiment_readiness(
        &self,
        db: &Connection,
        home: &Path,
    ) -> std::result::Result<Readiness, Error> {
        if !reviewed_controls::matching(&hash(&self.latest().plan)?)
            .is_some_and(|c| c.verified().is_ok_and(|i| i.executable()))
        {
            return Ok(Readiness::Unsupported);
        }

        if self.handoff().is_err() {
            return Ok(Readiness::Approval);
        }

        let tested = match Tested::current(db, self) {
            Ok(tested) => tested,
            Err(Failure::Blocked(Obstacle::Missing | Obstacle::Historical(Loss::Reapproved))) => {
                return Ok(Readiness::Preparation);
            }
            Err(Failure::Blocked(Obstacle::NoDraft | Obstacle::Unsettled)) => {
                // Live calls and missing receipts take precedence in status.
                // Only the current preparation explains this obstacle.
                let record = self
                    .preparation(None)
                    .ok_or_else(|| invalid("missing preparation"))?;

                // Accounting releases the slot without inventing a reply.
                // Infer a stop only while the abandoned job is still held.
                let stop = if record.held() {
                    record.interrupted()
                } else {
                    record.stop
                };

                return Ok(Readiness::PreparationStopped(stop));
            }
            Err(Failure::Blocked(Obstacle::Unassigned)) => return Ok(Readiness::Assignment),
            Err(Failure::QualificationRequired) => return Ok(Readiness::Qualification),
            Err(error) => return Ok(Readiness::Evaluator(refusal(error))),
        };

        let history = History::read(db).map_err(|e| invalid(&refusal(e)))?;

        if tested.needs_review() && history.approval(&tested).is_none() {
            return Ok(Readiness::HumanReview);
        }

        if slot_free(db).is_err() {
            return Ok(Readiness::Busy(history.holder(home, None)));
        }

        Ok(Readiness::Eligible)
    }
}

pub(in crate::experiment::planning) fn advance(
    home: &Path,
    review: &Review,
    approved: Option<&str>,
) -> std::result::Result<Action, Error> {
    #[cfg(test)]
    if let Some(pair) = Preview::rehearsal(home, review) {
        let (preview, signals) = pair.map_err(|e| invalid(&refusal(e)))?;
        return choose(home, preview, approved, &signals);
    }

    let preview = Preview::open(home, review).map_err(|s| invalid(&s))?;
    let signals = Signals::system().map_err(|e| invalid(&refusal(e)))?;
    choose(home, preview, approved, &signals)
}

/// Sharing this boundary with the offline rehearsal keeps simulations out
/// of the release client's installation and clock selection.
pub(in super::super::super) fn choose(
    home: &Path,
    preview: Preview,
    approved: Option<&str>,
    signals: &Signals,
) -> std::result::Result<Action, Error> {
    // A concurrent caller can finish a comparison between lookup and
    // freeze. Its new journal tip must not invite a second grant under
    // the same qualification. Admission still rechecks the frozen terms.
    if preview.compared {
        return Err(changed());
    }

    if let Some(pin) = approved {
        return reopen(home, preview.confirm(), pin, signals)
            .map(|grant| Action::Granted(Box::new(grant)));
    }

    let confirmation = &preview.confirmed;
    let terms = &confirmation.terms;
    let source = &terms.tested.basis.source;
    let mut db = planning::open(home)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS experiment_previews(
            id TEXT PRIMARY KEY, proposal TEXT NOT NULL, sha256 TEXT NOT NULL UNIQUE,
            issued_ms INTEGER NOT NULL, issued_tick INTEGER NOT NULL
        ) STRICT;",
    )?;
    tx.execute(
        "INSERT INTO experiment_previews VALUES(?,?,?,?,?)",
        (
            &terms.id,
            &source.proposal,
            &confirmation.sha256,
            i64::try_from(terms.issued_ms).map_err(|_| changed())?,
            i64::try_from(terms.issued_tick).map_err(|_| changed())?,
        ),
    )?;
    tx.commit()?;
    Ok(Action::Disclosed(json!({
        "state": "experiment_preview", "request_id": source.proposal,
        "draft_id": source.draft, "revision": source.draft_revision,
        "plan_revision": terms.tested.basis.revision,
        "qualification_id": terms.tested.qualification,
        "experiment_id": terms.id, "terms_sha256": confirmation.sha256,
        "synthetic": confirmation.synthetic(),
        "expires_unix_ms": terms.until(), "budget_ms": terms.setup.total_ms(),
        "summary": preview.summary, "details": preview.details,
        "reason": "No execution granted. The budget is already running.",
        "next": "Review all terms. Only with separate permission use tho experiment REQUEST_ID --grant-experiment TERMS_SHA256 --detach --json."
    })))
}

fn reopen(
    home: &Path,
    mut fresh: Confirmation,
    pin: &str,
    signals: &Signals,
) -> std::result::Result<Confirmation, Error> {
    let db = planning::open(home)?;
    let missing = Problem::refusal(
        "unknown_terms",
        "status",
        "unknown experiment approval. Check the proposal and preview again",
    );
    let terms = &mut fresh.terms;

    if !db.table_exists(None, "experiment_previews")? {
        return Err(missing);
    }

    let (id, issued_ms, issued_tick) = db.query_row(
        "SELECT id,issued_ms,issued_tick FROM experiment_previews WHERE proposal=? AND sha256=?",
        (&terms.tested.basis.source.proposal, pin),
        |row| Ok((row.get(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)),
    ).optional()?.ok_or(missing)?;

    // All other fields, including the journal tip, are freshly derived.
    // A new random ID or a restarted deadline would authorize different work.
    terms.id = id;
    terms.issued_ms = issued_ms.try_into().map_err(|_| changed())?;
    terms.issued_tick = issued_tick.try_into().map_err(|_| changed())?;
    fresh.sha256 = pin.into();
    fresh.verify().map_err(|_| changed())?;
    let terms = &fresh.terms;

    if terms
        .elapsed_us(signals)
        .is_none_or(|elapsed| elapsed >= terms.window_us())
    {
        return Err(Problem::refusal(
            "expired_terms",
            "status",
            "expired experiment preview or changed clock. Preview again",
        ));
    }

    Ok(fresh)
}

fn changed() -> Error {
    Problem::refusal(
        "stale_terms",
        "status",
        "Experiment preview changed. Check status and review fresh terms.",
    )
}
