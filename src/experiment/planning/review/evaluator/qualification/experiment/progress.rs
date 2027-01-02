//! Report the last comparison and the latest evaluator job independently.
//! Only a settled link has a stable pin. Nothing here probes an installation.

use super::*;
use crate::experiment::service;

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment::planning) enum Settlement {
    Unresolved,
    Running,
    Completed,
    Cancelled,
    Failed,
    Stopped,
}

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Comparison {
    pub id: String,
    pub qualification_id: String,
    pub sha256: Option<String>,
    pub historical: bool,
    pub execution: Settlement,
    pub synthetic: bool,
    pub progress: Activity,
}

impl Review {
    pub(in crate::experiment::planning) fn last_experiment(
        &self,
        db: &Connection,
        home: &Path,
    ) -> std::result::Result<Option<Comparison>, Error> {
        let history = History::read(db).map_err(|e| invalid(&refusal(e)))?;
        let Some((run, sha)) = history.runs(self.id()).next_back() else {
            return Ok(None);
        };

        let execution = if run.held() {
            run.pending_state(home)
        } else {
            run.settlement().map_err(|e| invalid(&refusal(e)))?
        };

        Ok(Some(Comparison {
            id: run.id().into(),
            qualification_id: run.tested().qualification.clone(),
            sha256: (!run.held()).then(|| sha.to_owned()),
            historical: !history.current(run.tested()),
            execution,
            synthetic: run.grant.synthetic(),
            progress: run.activity().map_err(|e| invalid(&refusal(e)))?,
        }))
    }

    pub(in crate::experiment::planning) fn last_qualification(
        &self,
        db: &Connection,
        home: &Path,
    ) -> std::result::Result<Option<Qualification>, Error> {
        let Some(record) = self.preparation(None) else {
            return Ok(None);
        };
        let preparation = &record.inputs.id;
        let Some(id) = storage::latest(db, preparation).map_err(|e| invalid(&refusal(e)))? else {
            return Ok(None);
        };
        let state = storage::State::load(db, preparation, &id).map_err(|e| invalid(&refusal(e)))?;
        // State::load verified this slot, its claim and reservations.
        // Damage to a predecessor still invalidates all derived progress.
        let held = state.held()
            && state.consent.terms.basis.source.proposal == self.id()
            && id
                .strip_prefix("qualification-")
                .is_some_and(|s| hex(s, 32));
        let execution = Qualification::execution(&state, home);

        let details = match replay::read(db, self, state) {
            Ok(reading) => Some(Details::new(&reading)),
            Err(_) if held => None,
            Err(error) => return Err(invalid(&refusal(error))),
        };

        Ok(Some(Qualification {
            id,
            execution,
            details,
        }))
    }
}

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Qualification {
    pub id: String,
    pub execution: Settlement,
    #[serde(flatten)]
    pub details: Option<Details>,
}

impl Qualification {
    fn execution(state: &storage::State, home: &Path) -> Settlement {
        use storage::End;

        if state.held() {
            let lost = state.end.is_some() || service::owner_departed(home, &state.owner);
            return if lost {
                Settlement::Unresolved
            } else {
                Settlement::Running
            };
        }

        match state.end {
            Some(End::Published { .. }) => Settlement::Completed,
            Some(End::Cancelled) => Settlement::Cancelled,
            Some(End::Expired | End::Retired | End::Lost) => Settlement::Stopped,
            _ => Settlement::Failed,
        }
    }
}

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Details {
    decision_id: String,
    preparation_id: String,
    pub synthetic: bool,
    pub passed: Option<bool>,
    trials: usize,
    matched: Option<usize>,
    attempt_limit: usize,
    attempts: usize,
    receipts: usize,
    remaining_attempts: usize,
    deadline_unix_ms: u64,
    time_limit_ms: Option<u64>,
    remaining_ms: Option<u64>,
}

impl Details {
    fn new(reading: &replay::Reading) -> Self {
        let state = &reading.state;
        let terms = &state.consent.terms;
        let attempt_limit = terms.assignment.attempts().count();
        let latest = state.intents.last().map_or(state.admitted_ms, |i| {
            i.receipt.as_ref().map_or(i.at_ms, |r| r.at_ms)
        });

        let matched = Self::matched(reading);
        let receipts = state.intents.iter().filter(|i| i.receipt.is_some()).count();

        let remaining_ms = if receipts != state.intents.len() {
            None
        } else if matches!(state.end, Some(storage::End::Expired)) {
            Some(0)
        } else {
            Some(terms.budget.deadline_ms.saturating_sub(latest))
        };

        Self {
            decision_id: terms.basis.decision.clone(),
            preparation_id: terms.preparation.clone(),
            synthetic: terms.assignment.pins.mode == Mode::Simulated,
            passed: matched.map(|n| n == terms.budget.trials),
            trials: terms.budget.trials,
            matched,
            attempt_limit,
            attempts: state.intents.len(),
            receipts,
            remaining_attempts: attempt_limit.saturating_sub(state.intents.len()),
            deadline_unix_ms: terms.budget.deadline_ms,
            time_limit_ms: terms
                .boundary
                .as_ref()
                .and_then(|b| terms.budget.deadline_ms.checked_sub(b.issued_ms)),
            remaining_ms,
        }
    }

    fn matched(reading: &replay::Reading) -> Option<usize> {
        let [finding] = reading.result.as_ref()?.findings.as_slice() else {
            return None;
        };
        Some(
            finding
                .judgments
                .values()
                .filter(|j| **j == controls::Judgment::Matched)
                .count(),
        )
    }
}

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Activity {
    pub attempt_limit: usize,
    pub attempts: usize,
    pub receipts: usize,
    pub remaining_attempts: usize,
    pub scan_limit: usize,
    pub confirmed_scans: usize,
    pub tool_start_limit: usize,
    pub confirmed_tool_starts: usize,
    pub deadline_unix_ms: u64,
    pub time_limit_us: u64,
    pub elapsed_us: Option<u64>,
    pub remaining_us: Option<u64>,
}

impl Run {
    fn pending_state(&self, home: &Path) -> Settlement {
        let uncertain = service::owner_departed(home, &self.owner)
            || matches!(self.stop, Some(evidence::Stop::OwnerLost))
            || self.attempts.last().is_some_and(|a| a.loss.is_some())
            || matches!(self.disposal, Some(evidence::Disposal::Lost(_)));

        if uncertain {
            Settlement::Unresolved
        } else {
            Settlement::Running
        }
    }

    pub(super) fn settlement(&self) -> Result<Settlement> {
        use evidence::Stop;
        ensure(!self.held(), "experiment not settled")?;
        Ok(match self.stop {
            Some(Stop::Cancelled) => Settlement::Cancelled,
            Some(Stop::CollectorUnavailable | Stop::InstallationChanged) => Settlement::Failed,
            Some(_) => Settlement::Stopped,
            None if self.complete()? => Settlement::Completed,
            None => Settlement::Failed,
        })
    }

    pub(super) fn activity(&self) -> Result<Activity> {
        use evidence::{Cause, Outcome};
        let terms = &self.grant.terms;

        let elapsed_us = measured_us(match self.settled_us {
            Some(at) => at,
            None => self.latest()?,
        });

        let scan_limit = terms.order.len();
        let attempt_limit = self.attempt_limit();
        // Building the evaluator takes two tool starts in a single intent.
        let tool_start_limit = attempt_limit - scan_limit + 1;
        let confirmed_scans = self.attempts.iter().filter(|a| {
            matches!(a.receipt.as_ref().map(|r| &r.outcome), Some(Outcome::Scan(s)) if s.started)
                || matches!(a.loss.as_ref().map(|l| &l.cause), Some(Cause::LostCollector(_)))
        }).count();
        let confirmed_tool_starts = self
            .attempts
            .iter()
            .filter_map(|a| a.progress.as_ref())
            .flat_map(|p| &p.row.steps)
            .filter(|s| s.executed_sha256.is_some())
            .count();

        let remaining_us = if self.pending() {
            None
        } else if matches!(self.stop, Some(evidence::Stop::Expired)) {
            Some(0)
        } else {
            elapsed_us.map(|n| terms.window_us().saturating_sub(n))
        };

        Ok(Activity {
            attempt_limit,
            attempts: self.attempts.len(),
            receipts: self.attempts.iter().filter(|a| a.receipt.is_some()).count(),
            remaining_attempts: attempt_limit.saturating_sub(self.attempts.len()),
            scan_limit,
            confirmed_scans,
            tool_start_limit,
            confirmed_tool_starts,
            deadline_unix_ms: terms.until(),
            time_limit_us: terms.window_us(),
            elapsed_us,
            remaining_us,
        })
    }
}
