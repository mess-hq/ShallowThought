//! Count durable intents separately from receipts. Only the review linked
//! to the original proposal draws on the initial planning grant.

use serde::Serialize;

use super::{History, Mark, Review, continuation};
use crate::experiment::planning::record::{Completion, Record, Stop};

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Providers {
    pub planning: Planning,
    pub(super) total: Calls,
    pub review_id: Option<String>,
    pub decision_id: Option<String>,
    pub preparation_id: Option<String>,
    pub held: Option<Job>,
}

/// A follow-up has its own ceiling. In particular a perspective round
/// can still be in flight after all original planning calls were spent.
#[derive(Serialize)]
pub(in crate::experiment::planning) struct Job {
    pub id: String,
    deadline_unix_ms: u64,
    call_limit: usize,
    attempts: usize,
    receipts: usize,
    remaining_calls: usize,
}

impl Job {
    pub(super) fn new(
        id: &str,
        deadline: u64,
        limit: usize,
        attempts: usize,
        receipts: usize,
    ) -> Self {
        Self {
            id: id.into(),
            deadline_unix_ms: deadline,
            call_limit: limit,
            attempts,
            receipts,
            remaining_calls: limit.saturating_sub(attempts),
        }
    }
}

#[derive(Serialize)]
pub(in crate::experiment::planning) struct Planning {
    pub call_limit: usize,
    pub attempts: usize,
    pub receipts: usize,
    pub remaining_calls: usize,
    pub time_limit_ms: u64,
    pub deadline_unix_ms: u64,
    pub elapsed_ms: Option<u64>,
    pub remaining_ms: Option<u64>,
}

impl Planning {
    fn new(record: &Record, calls: &Calls, last: u64, expired: bool) -> Option<Self> {
        let time_limit_ms = record.deadline_ms.checked_sub(record.accepted_ms)?;
        // Monotonic expiry, a skipped review or a backwards clock can
        // exhaust the grant without a reliable wall-clock end time.
        let elapsed_ms = last
            .checked_sub(record.accepted_ms)
            .filter(|_| !expired || last >= record.deadline_ms);

        let remaining_ms = if calls.attempts != calls.receipts {
            None
        } else if expired {
            Some(0)
        } else {
            elapsed_ms.map(|n| time_limit_ms.saturating_sub(n))
        };

        Some(Self {
            call_limit: record.inputs.calls,
            attempts: calls.attempts,
            receipts: calls.receipts,
            remaining_calls: record.inputs.calls.saturating_sub(calls.attempts),
            time_limit_ms,
            deadline_unix_ms: record.deadline_ms,
            elapsed_ms,
            remaining_ms,
        })
    }
}

#[derive(Serialize)]
pub(super) struct Calls {
    attempts: usize,
    receipts: usize,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    estimated_cost_usd: Option<f64>,
}

impl Calls {
    fn new() -> Self {
        Self {
            attempts: 0,
            receipts: 0,
            input_tokens: Some(0),
            output_tokens: Some(0),
            estimated_cost_usd: Some(0.0),
        }
    }

    pub(super) fn add<V>(&mut self, receipt: Option<&Completion<V>>) {
        self.attempts += 1;
        self.receipts += usize::from(receipt.is_some());
        let observed = receipt.map(|done| &done.observation);
        let usage = observed.and_then(|o| o.usage);
        self.input_tokens = self
            .input_tokens
            .and_then(|n| n.checked_add(usage?.input_tokens?));
        self.output_tokens = self
            .output_tokens
            .and_then(|n| n.checked_add(usage?.output_tokens?));
        self.estimated_cost_usd = self
            .estimated_cost_usd
            .and_then(|n| Some(n + observed?.estimated_cost_usd.as_ref()?.as_f64()?))
            .filter(|n| n.is_finite());
    }
}

impl History {
    pub(in crate::experiment::planning) fn providers(&self) -> Option<Providers> {
        let record = &self.record;
        let mut total = Calls::new();
        let mut last = record.accepted_ms;
        let mut expired = record.stop == Some(Stop::Expired);

        for attempt in &record.attempts {
            let done = attempt.completion.as_ref();
            total.add(done);
            last = done.map_or(attempt.started_ms, |c| c.settled_ms);
            expired |= done.is_some_and(|c| c.late(attempt.started_ms, record.deadline_ms));
        }

        let review = self.review.as_ref();
        expired |= review.is_some_and(|r| r.initial_review_expired);

        if let Some(turn) = review.and_then(|r| {
            r.turns
                .iter()
                .find(|t| t.intent.parent.as_deref() == Some(&record.inputs.id))
        }) {
            let done = turn.completion.as_ref().map(|c| &c.result);
            total.add(done);
            last = done.map_or(turn.intent.accepted_ms, |c| c.settled_ms);
            expired |= turn.completion.as_ref().is_some_and(|c| turn.expired(c));
        }

        let planning = Planning::new(record, &total, last, expired)?;

        let held = record.held().then(|| {
            Job::new(
                &record.inputs.id,
                record.deadline_ms,
                record.inputs.calls,
                total.attempts,
                total.receipts,
            )
        });

        let mut progress = Providers {
            planning,
            total,
            held,
            review_id: None,
            decision_id: None,
            preparation_id: None,
        };

        if let Some(review) = review {
            review.include_calls(&mut progress)?;
        }

        Some(progress)
    }
}

impl Review {
    fn include_calls(&self, progress: &mut Providers) -> Option<()> {
        // A damaged suffix cannot establish a total, even if the first
        // request still verifies independently.
        if self.problem.is_some() {
            return None;
        }

        self.rounds.intact().ok()?;
        self.preparations.intact().ok()?;
        progress.review_id = self.methodology(self.number()).map(|t| t.id().into());
        progress.decision_id = self.receipt().ok().map(|(d, _)| d.id.clone());

        for turn in &self.turns {
            if turn.intent.parent.as_deref() != Some(self.id()) {
                progress
                    .total
                    .add(turn.completion.as_ref().map(|c| &c.result));
            }
        }

        // Each review intent names one durable call, including a
        // conditional review sharing its parent's grant and deadline.
        if let Some(turn) = self.pending() {
            progress.held = Some(Job::new(turn.id(), turn.intent.deadline_ms, 1, 1, 0));
        }

        self.rounds.count_calls(progress);
        self.preparations.count_calls(progress);
        Some(())
    }

    pub(in crate::experiment::planning) fn missing_method(&self) -> Option<Stop> {
        if let Some(turn) = self.methodology(self.number()) {
            return match (turn.mark, &turn.completion) {
                (Some(Mark::Cancel), _) => Some(Stop::Cancelled),
                (Some(Mark::Account), _) => Some(Stop::Accounted),
                (_, Some(done)) if turn.expired(done) => Some(Stop::Expired),
                _ => None,
            };
        }

        match self.skipped {
            Some(continuation::Reason::Cancelled) => Some(Stop::Cancelled),
            Some(continuation::Reason::Deadline) => Some(Stop::Expired),
            _ => None,
        }
    }
}
