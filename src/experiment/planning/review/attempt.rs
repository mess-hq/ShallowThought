//! One launch of one agent. A round and an evaluator preparation account
//! for it alike, so neither can understate what a lost call may have cost.

use serde::{Deserialize, Serialize};

use crate::experiment::{
    investigation::research::FailureKind,
    planning::record::Completion,
    worker::{Policy, ReadOnlyReply, Runtime},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt<V> {
    pub started_ms: u64,
    /// Saved before the prompt can leave. Without it, a lost attempt got no
    /// further than its login check.
    pub sent_ms: Option<u64>,
    pub completion: Option<Completion<V>>,
    /// Settled after the operation stopped. Kept, but never counted.
    pub late: bool,
}

impl<V> Attempt<V> {
    /// Only a runtime whose policy checks the login first can start with
    /// its prompt unsent. For any other, record a possible delivery now.
    pub fn begin(runtime: &Runtime, now: u64) -> Self {
        let withheld = matches!(runtime.policy(), Some(Policy::Checked(_)));
        Self {
            started_ms: now,
            sent_ms: (!withheld).then_some(now),
            completion: None,
            late: false,
        }
    }

    /// Returns whether the reply came too late for its own deadline.
    pub fn complete(
        &mut self,
        reply: ReadOnlyReply,
        validation: V,
        elapsed_ms: u64,
        now: u64,
        deadline: u64,
    ) -> bool {
        let done = Completion {
            elapsed_ms,
            settled_ms: now,
            status: reply.status,
            observation: reply.observation,
            preflight_confirmed: reply.preflight_confirmed,
            message: reply.message,
            validation,
        };
        let expired = done.late(self.started_ms, deadline);
        self.completion = Some(done);
        expired
    }

    pub fn consistent(&self, runtime: &Runtime, accepted: u64, deadline: u64) -> bool {
        let Some(policy) = runtime.policy() else {
            return false;
        };

        let checked = policy.check().is_some();

        if !(accepted..deadline).contains(&self.started_ms)
            || (!checked && self.sent_ms != Some(self.started_ms))
        {
            return false;
        }

        let Some(done) = &self.completion else {
            return !self.late;
        };

        let confirmed = done.preflight_confirmed == Some(true);
        let launch = matches!(done.message, Err(FailureKind::Launch));
        let sent = !checked
            || match self.sent_ms {
                Some(_) => confirmed,
                None => !confirmed || launch,
            };

        sent && done.consistent(runtime) && (self.late || !done.late(self.started_ms, deadline))
    }

    fn exposure(&self) -> Exposure {
        let launched = self
            .completion
            .as_ref()
            .is_none_or(|done| !matches!(done.message, Err(FailureKind::Launch)));

        if self.sent_ms.is_some() && launched {
            Exposure::Possible
        } else {
            Exposure::Unsent
        }
    }
}

/// What one attempt may have cost, from the durable record alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Exposure {
    Unstarted,
    Unsent,
    Possible,
}

impl Exposure {
    pub fn of<V>(attempt: Option<&Attempt<V>>) -> Self {
        attempt.map_or(Self::Unstarted, Attempt::exposure)
    }
}

#[cfg(test)]
mod tests;
