//! Rebuild an experiment from today's authority and inputs, keeping the
//! original reservation identity and clock. Neither command issues a review.

use rusqlite::OptionalExtension;
use serde_json::{Value, json};

use super::*;
use crate::experiment::{reviewed_controls, service};

pub(in crate::experiment::planning) enum Settlement {
    Unresolved,
    Running,
    Historical,
    Complete,
    Stopped,
}

pub(in crate::experiment::planning) enum Readiness {
    Unsupported,
    Approval,
    Evaluator(String),
    HumanReview,
    Eligible,
}

pub(in crate::experiment::planning) enum Progress {
    Qualifying,
    QualificationHold(String),
    Recorded {
        id: String,
        sha256: Option<String>,
        state: Settlement,
        synthetic: bool,
    },
}

pub(in crate::experiment::planning) enum Action {
    Disclosed(Value),
    Granted(Box<Confirmation>),
}

impl Review {
    /// A hold survives withdrawal or revision. A newer qualification can
    /// also be in flight when this proposal already has a settled run.
    pub(in crate::experiment::planning) fn experiment_progress(
        &self,
        db: &Connection,
        home: &Path,
    ) -> std::result::Result<Option<Progress>, Error> {
        if let Some(hold) = self.qualification_hold(db, home)? {
            return Ok(Some(hold));
        }

        let history = History::read(db).map_err(|e| invalid(&refusal(e)))?;
        let Some((run, sha)) = history.last_run(self.id()) else {
            return Ok(None);
        };

        Ok(Some(Progress::Recorded {
            id: run.id().into(),
            sha256: (!run.held()).then(|| sha.to_owned()),
            state: settlement(&history, run, home)?,
            synthetic: run.tested().mode == Mode::Simulated,
        }))
    }

    /// Only for a current, supported design. Never resolve a collector or
    /// claim readiness of an installation while looking up an ID.
    pub(in crate::experiment::planning) fn experiment_readiness(
        &self,
        db: &Connection,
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
            Err(error) => return Ok(Readiness::Evaluator(refusal(error))),
        };

        if tested.needs_review()
            && History::read(db)
                .map_err(|e| invalid(&refusal(e)))?
                .approval(&tested)
                .is_none()
        {
            return Ok(Readiness::HumanReview);
        }

        Ok(Readiness::Eligible)
    }

    fn qualification_hold(
        &self,
        db: &Connection,
        home: &Path,
    ) -> std::result::Result<Option<Progress>, Error> {
        let Some(record) = self.preparation(None) else {
            return Ok(None);
        };
        let preparation = &record.inputs.id;
        let Some(id) = storage::latest(db, preparation).map_err(|e| invalid(&refusal(e)))? else {
            return Ok(None);
        };
        let saved = storage::State::load(db, preparation, &id).map_err(|e| invalid(&refusal(e)))?;

        if !saved.held() {
            return Ok(None);
        }

        if saved.end.is_some() || service::owner_departed(home, &saved.owner) {
            return Ok(Some(Progress::QualificationHold(id)));
        }

        Ok(Some(Progress::Qualifying))
    }
}

fn settlement(history: &History, run: &Run, home: &Path) -> std::result::Result<Settlement, Error> {
    if run.held() {
        let uncertain = service::owner_departed(home, &run.owner)
            || matches!(run.stop, Some(evidence::Stop::OwnerLost))
            || run.attempts.last().is_some_and(|a| a.loss.is_some())
            || matches!(run.disposal, Some(evidence::Disposal::Lost(_)));

        return Ok(if uncertain {
            Settlement::Unresolved
        } else {
            Settlement::Running
        });
    }

    if !history.current(run.tested()) {
        return Ok(Settlement::Historical);
    }

    if run.complete().map_err(|e| invalid(&refusal(e)))? {
        return Ok(Settlement::Complete);
    }

    Ok(Settlement::Stopped)
}

pub(in crate::experiment::planning) fn advance(
    home: &Path,
    review: &Review,
    approved: Option<&str>,
) -> std::result::Result<Action, Error> {
    #[cfg(test)]
    if let Some(pair) = Preview::rehearsal(home, review) {
        let (preview, signals) = pair.map_err(|e| invalid(&refusal(e)))?;
        return choose(home, preview, approved, &signals).map_err(|e| invalid(&refusal(e)));
    }

    let preview = Preview::open(home, review).map_err(|s| invalid(&s))?;
    let signals = Signals::system().map_err(|e| invalid(&refusal(e)))?;
    choose(home, preview, approved, &signals).map_err(|e| invalid(&refusal(e)))
}

/// Sharing this boundary with the offline rehearsal keeps simulations out
/// of the release client's installation and clock selection.
fn choose(
    home: &Path,
    preview: Preview,
    approved: Option<&str>,
    signals: &Signals,
) -> Result<Action> {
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
            i64::try_from(terms.issued_ms).map_err(|_| Failure::Missing)?,
            i64::try_from(terms.issued_tick).map_err(|_| Failure::Missing)?,
        ),
    )?;
    tx.commit()?;
    Ok(Action::Disclosed(json!({
        "state": "experiment_preview", "request_id": source.proposal,
        "draft_id": source.draft, "revision": source.draft_revision,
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
) -> Result<Confirmation> {
    let db = planning::open(home)?;
    let missing =
        Failure::Experiment("unknown experiment approval. Check the proposal and preview again");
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
    terms.issued_ms = issued_ms.try_into().map_err(|_| Failure::Missing)?;
    terms.issued_tick = issued_tick.try_into().map_err(|_| Failure::Missing)?;
    fresh.sha256 = pin.into();
    fresh.verify()?;
    let terms = &fresh.terms;
    ensure(
        terms
            .elapsed_us(signals)
            .is_some_and(|elapsed| elapsed < terms.window_us()),
        "expired experiment preview or changed clock. Preview again",
    )?;
    Ok(fresh)
}
