//! One immutable proposal revision. An intent without a completion may have
//! cost money. A settled selection alone gives a successor no launch rights.

use serde::{Deserialize, Serialize};

use super::{
    ATTACHED_GRANT, Error, GRANT, Grant, Inputs, ORIGINAL_GRANT, Submission, author_calls,
    contract::{self, Answer, Request, Role, Validation},
    digest, hash, invalid,
    inventory::Excerpt,
};
use crate::experiment::{
    investigation::research::FailureKind,
    process::{LIMIT, Status},
    worker::{Observation, ReadOnlyReply, Runtime},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Stop {
    Cancelled,
    Expired,
    Interrupted,
    Uncertain,
    /// A person recorded that they accounted for an unsettled call. Its
    /// result, usage and cost stay unknown, and it releases the slot.
    Accounted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub version: u32,
    pub inputs: Inputs,
    pub grant: Grant,
    pub owner: String,
    pub build: String,
    pub accepted_ms: u64,
    pub deadline_ms: u64,
    pub attempts: Vec<Attempt>,
    pub selected: Vec<Excerpt>,
    pub stop: Option<Stop>,
}

impl Record {
    pub fn new(job: &Submission, owner: &str, build: &str, now: u64) -> Self {
        Self {
            version: job.inputs.record_version(),
            inputs: job.inputs.clone(),
            grant: job.grant.clone(),
            owner: owner.into(),
            build: build.into(),
            accepted_ms: now,
            deadline_ms: now + job.inputs.seconds * 1000,
            attempts: Vec::new(),
            selected: Vec::new(),
            stop: None,
        }
    }

    /// Only a settled, successful response can supply a plan. The same
    /// gate controls the original view and the first review revision.
    pub fn answer(&self) -> Option<Answer> {
        if self.stop.is_some() {
            return None;
        }

        let done = self.attempts.last()?.completion.as_ref()?;

        if !matches!(
            done.validation,
            Validation::Proposal | Validation::Clarification
        ) {
            return None;
        }

        contract::answer(done.message.as_ref().ok()?)
    }

    pub fn outstanding(&self) -> bool {
        self.attempts.last().is_some_and(|a| a.completion.is_none())
    }

    /// Use the same outcome for a read while offline and for the next
    /// owner's durable reconciliation. Neither path resumes a grant.
    pub fn interrupted(&self) -> Stop {
        if self.outstanding() {
            Stop::Uncertain
        } else {
            Stop::Interrupted
        }
    }

    pub fn next(&self) -> Option<Role> {
        if self.stop.is_some() {
            return None;
        }

        match self.attempts.last() {
            None if !self.inputs.inventory.entries.is_empty() => Some(Role::Select),
            None => Some(Role::Propose),
            Some(turn) if turn.selected().is_some() => Some(Role::Propose),
            _ => None,
        }
    }

    pub fn held(&self) -> bool {
        self.stop != Some(Stop::Accounted) && (self.outstanding() || self.next().is_some())
    }

    /// The only way out of an unsettled call. The attempt keeps no
    /// completion, so nothing recorded here can pass for a result.
    pub fn account(&mut self) -> Result<(), Error> {
        if self.stop != Some(Stop::Uncertain) || !self.outstanding() {
            return Err(unsettled());
        }

        self.stop = Some(Stop::Accounted);
        Ok(())
    }

    pub fn begin(&mut self, role: Role, started_ms: u64) -> Result<(), Error> {
        if self.next() != Some(role) || started_ms >= self.deadline_ms {
            return Err(damaged());
        }

        let request = self.request(role);
        self.attempts.push(Attempt {
            id: self.attempt_id(self.attempts.len()),
            started_ms,
            stdin_sha256: hash(&request)?,
            schema_sha256: digest(role.schema().as_bytes()),
            request,
            completion: None,
        });
        Ok(())
    }

    pub fn complete(
        &mut self,
        id: &str,
        reply: ReadOnlyReply,
        elapsed_ms: u64,
        settled_ms: u64,
        eligible: &mut Vec<Excerpt>,
    ) -> Result<(), Error> {
        let attempt = self
            .attempts
            .last_mut()
            .filter(|a| a.id == id && a.completion.is_none())
            .ok_or_else(damaged)?;

        if matches!(self.stop, Some(Stop::Uncertain | Stop::Accounted)) {
            return Err(damaged());
        }

        let validation = reply
            .message
            .as_ref()
            .map_or(Validation::Failed, |s| attempt.request.validate(s));

        if let Validation::Selected(ids) = &validation {
            for id in ids {
                let i = eligible
                    .iter()
                    .position(|x| &x.source.id == id)
                    .ok_or_else(damaged)?;
                self.selected.push(eligible.swap_remove(i));
            }
        }

        eligible.clear();
        let done = Completion {
            elapsed_ms,
            settled_ms,
            status: reply.status,
            observation: reply.observation,
            preflight_confirmed: reply.preflight_confirmed,
            message: reply.message,
            validation,
        };

        if self.stop.is_none() && done.late(attempt.started_ms, self.deadline_ms) {
            self.stop = Some(Stop::Expired);
        }

        attempt.completion = Some(done);
        Ok(())
    }

    /// Rebuild both requests from versioned, retained data. A checksum
    /// travelling with the record provides integrity, never authenticity.
    pub fn verify(&self) -> Result<(), Error> {
        let grant = match self.version {
            1 => ORIGINAL_GRANT,
            2 | 3 if self.inputs.profile.is_empty() => return Err(super::settings::unbound()),
            2 => GRANT,
            3 => ATTACHED_GRANT,
            _ => return Err(unsupported()),
        };

        let inputs = &self.inputs;

        // Integrity and order only. Admission policy applied once, when the
        // owner accepted the request, and may have changed since.
        if !inputs.consistent()
            || self.grant.name != grant
            || !self.grant.check(inputs)
            || self.owner.is_empty()
            || self.build.is_empty()
            || self.deadline_ms.checked_sub(self.accepted_ms) != inputs.seconds.checked_mul(1000)
            || self.attempts.len() > author_calls(&inputs.inventory)
            || (self.stop == Some(Stop::Interrupted)
                && self.attempts.last().is_some_and(|t| t.selected().is_none()))
            || (matches!(self.stop, Some(Stop::Uncertain | Stop::Accounted)) && !self.outstanding())
            || (self.outstanding() && matches!(self.stop, Some(Stop::Expired | Stop::Interrupted)))
        {
            return Err(damaged());
        }

        self.check_selected()?;

        let mut role = if inputs.inventory.entries.is_empty() {
            Role::Propose
        } else {
            Role::Select
        };

        let mut previous = self.accepted_ms;

        for (i, turn) in self.attempts.iter().enumerate() {
            if turn.request != self.request(role)
                || turn.id != self.attempt_id(i)
                || turn.stdin_sha256 != hash(&turn.request)?
                || turn.schema_sha256 != digest(role.schema().as_bytes())
                || !(previous..self.deadline_ms).contains(&turn.started_ms)
                || (i + 1 < self.attempts.len() && turn.selected().is_none())
            {
                return Err(damaged());
            }

            if let Some(done) = &turn.completion {
                done.check(&turn.request, &inputs.runtime)?;

                if done.late(turn.started_ms, self.deadline_ms)
                    && (i + 1 != self.attempts.len()
                        || !matches!(self.stop, Some(Stop::Expired | Stop::Cancelled)))
                {
                    return Err(damaged());
                }

                previous = done.settled_ms;
            }

            role = Role::Propose;
        }

        Ok(())
    }

    fn check_selected(&self) -> Result<(), Error> {
        let ids = self
            .attempts
            .first()
            .and_then(Attempt::selected)
            .unwrap_or_default();

        if ids.len() != self.selected.len()
            || !ids
                .iter()
                .zip(&self.selected)
                .all(|(id, x)| self.inputs.inventory.get(id).is_some_and(|e| e.matches(x)))
        {
            return Err(damaged());
        }

        Ok(())
    }

    fn request(&self, role: Role) -> Request {
        Request::new(
            role,
            &self.inputs.brief,
            &self.inputs.inventory,
            &self.selected,
        )
    }

    fn attempt_id(&self, index: usize) -> String {
        format!("{}-call-{}", self.inputs.id, index + 1)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    pub id: String,
    pub started_ms: u64,
    pub request: Request,
    pub stdin_sha256: String,
    pub schema_sha256: String,
    pub completion: Option<Completion>,
}

impl Attempt {
    fn selected(&self) -> Option<&[String]> {
        match &self.completion.as_ref()?.validation {
            Validation::Selected(ids) => Some(ids),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Completion<V = Validation> {
    pub elapsed_ms: u64,
    pub settled_ms: u64,
    pub status: Status,
    pub observation: Observation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preflight_confirmed: Option<bool>,
    pub message: Result<String, FailureKind>,
    pub validation: V,
}

impl Completion {
    fn check(&self, request: &Request, runtime: &Runtime) -> Result<(), Error> {
        let expected = self
            .message
            .as_ref()
            .map_or(Validation::Failed, |s| request.validate(s));

        if expected != self.validation || !self.consistent(runtime) {
            return Err(damaged());
        }

        Ok(())
    }
}

impl<V> Completion<V> {
    // Neither a clock step nor a plausible final event can extend the grant.
    pub(super) fn late(&self, started: u64, deadline: u64) -> bool {
        self.status == Status::Timeout
            || self.settled_ms < started
            || self.settled_ms >= deadline
            || self.elapsed_ms >= deadline.saturating_sub(started)
    }

    pub(super) fn consistent(&self, runtime: &Runtime) -> bool {
        let (Some(live), Some(policy)) = (runtime.live(), runtime.policy()) else {
            return false;
        };
        let model = live.model;
        let obs = &self.observation;
        let required = policy.check().is_some();

        let preflight = match self.preflight_confirmed {
            None => !required || matches!(self.message, Err(FailureKind::Launch)),
            Some(true) => required,
            Some(false) => {
                required
                    && matches!(self.message, Err(FailureKind::Unauthenticated))
                    && obs.is_empty()
            }
        };

        let different = obs.observed_model.as_deref().is_some_and(|s| s != model);

        let valid = match &self.message {
            Ok(text) => self.status == Status::Exit(0) && !different && text.len() <= LIMIT,
            Err(FailureKind::Launch) => {
                matches!(
                    self.status,
                    Status::Io(_) | Status::Cancelled | Status::Timeout
                ) && obs.is_empty()
            }
            Err(reason) => reason.consistent(&self.status, obs, different),
        };

        valid
            && preflight
            && obs.valid_for(runtime)
            && !matches!(&self.status, Status::Io(s) if s != "worker I/O failed")
    }
}

pub(super) fn unsettled() -> Error {
    invalid("no unsettled planning call to account for. Reopen the draft")
}

pub(super) fn unsupported() -> Error {
    invalid("unsupported planning record version. Use the tho build that wrote it")
}

pub(super) fn damaged() -> Error {
    invalid("damaged planning record. Preserve the private history and inspect another revision")
}
