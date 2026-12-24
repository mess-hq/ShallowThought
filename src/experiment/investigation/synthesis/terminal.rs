//! Bind a public explanation to the full private history. Journal and
//! portable evidence project the same local attempts, including stream
//! digests. The request never contains these identities or diagnostics.

use serde::Serialize;

use super::super::{evidence::Stop, history::History, research};
use super::{Error, Request, Skip, digest};
use crate::experiment::{Review, Verdict, bundle, plan::Plan, process::Status, store::Journal};

#[derive(Serialize)]
struct Parents<'a> {
    run: &'a str,
    approved_plan: &'a str,
    started: u64,
    deadline: u64,
    closed: &'a Option<Status>,
    research: &'a [research::Attempt],
    local: &'a [bundle::Attempt],
}

pub(in crate::experiment) struct Terminal {
    pub(super) history_sha256: String,
    pub(super) parent_attempt_id: Option<String>,
    pub(super) earliest: u64,
    pub(super) deadline: u64,
    pub(super) runtime: crate::experiment::worker::Runtime,
    pub(super) request: Result<Request, Skip>,
}

impl Terminal {
    pub fn journal(j: &Journal, review: &Review) -> Result<Self, Error> {
        if j.pending.is_some() || j.pending_research().is_some() {
            return Err(invalid());
        }

        let local = j
            .completed
            .iter()
            .map(|c| {
                let intent = &c.intent;
                Ok(bundle::Attempt::recorded(
                    intent.step,
                    c.elapsed_ms,
                    &c.capture,
                    Some((&intent.id, intent.started_ms)),
                    j.probe(intent.step)?,
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Self::new(
            review,
            j.plan.as_ref(),
            Parents {
                run: &j.run_id,
                approved_plan: j.approved_plan_id.as_deref().ok_or(Error::PlanApproval)?,
                started: j.investigation_start()?,
                deadline: j.deadline_ms,
                closed: &j.closed,
                research: &j.turns,
                local: &local,
            },
        )
    }

    pub fn saved(record: &bundle::Record, review: &Review) -> Result<Self, Error> {
        let evidence = record.investigation.as_ref().ok_or_else(invalid)?;
        Self::new(
            review,
            record.plan.as_ref(),
            Parents {
                run: &evidence.run_id,
                approved_plan: &evidence.approved_plan_id,
                started: evidence.started_unix_ms,
                deadline: evidence.deadline_unix_ms,
                closed: &evidence.closed,
                research: &evidence.turns,
                local: &record.attempts,
            },
        )
    }

    fn new(review: &Review, plan: Option<&Plan>, parents: Parents<'_>) -> Result<Self, Error> {
        let policy = plan
            .filter(|p| p.plan_id == parents.approved_plan)
            .and_then(|p| p.effective.research())
            .filter(|p| p.synthesis.is_some())
            .ok_or_else(invalid)?;
        let finding = review.finding().ok_or_else(invalid)?;

        if review.needs_research() || review.required().is_some() || finding.stop_reason.is_none() {
            return Err(invalid());
        }

        let history = History::new(finding, None);

        let request = match eligibility(review, &history) {
            Err(reason) => Err(reason),
            Ok(()) => Request::bounded(policy, &history)?.ok_or(Skip::RequestLimit),
        };

        let last = parents.local.last();
        let earliest = last
            .and_then(|a| a.started_unix_ms)
            .unwrap_or(parents.started);
        let research_end = parents
            .research
            .last()
            .and_then(|a| a.completion.as_ref())
            .map_or(parents.started, |c| c.finished_unix_ms);
        let identity = (
            "tho.synthesis.history.v1",
            &parents,
            finding,
            review.verdict(),
        );
        Ok(Self {
            history_sha256: digest(&serde_json::to_vec(&identity)?),
            parent_attempt_id: last.and_then(|a| a.id.clone()),
            earliest: earliest.max(research_end),
            deadline: parents.deadline,
            runtime: policy.runtime.clone(),
            request,
        })
    }
}

fn eligibility(review: &Review, history: &History<'_>) -> Result<(), Skip> {
    let finding = history.finding;

    match finding.stop_reason {
        Some(Stop::FirstMatch) => return Err(Skip::FirstMatch),
        Some(Stop::InputMutated) => return Err(Skip::Mutation),
        Some(Stop::Abstained) => return Err(Skip::ResearchAbstained),
        _ if review.verdict() == Verdict::Unresolved => return Err(Skip::Unresolved),
        _ if finding.incomplete.is_some() => return Err(Skip::Incomplete),
        Some(
            Stop::MultipleSurvivors
            | Stop::InputsExhausted
            | Stop::IncumbentSurvived
            | Stop::ReopenLimit
            | Stop::InsufficientExplanations,
        ) => {}
        _ => return Err(Skip::Incomplete),
    }

    if history.checks.iter().any(|c| c.usable().is_none())
        || !history.hypotheses.values().any(|h| h.tests > 0)
    {
        return Err(Skip::NoTest);
    }

    Ok(())
}

fn invalid() -> Error {
    Error::Invalid("synthesis requires a final investigation and approved brief-v1 plan".into())
}
