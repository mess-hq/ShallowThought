//! Each turn has one durable intent and at most one result. Even a valid
//! late answer stays an observation and cannot change the reviewed plan.

use serde::{Deserialize, Serialize};

use super::{
    super::record,
    Intent, Review, Revision, Role,
    contract::{self, Reply, Validation},
    damaged, hash, invalid,
};
use crate::experiment::{Error, worker::ReadOnlyReply};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mark {
    Cancel,
    Lost,
    Account,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Completion {
    pub id: String,
    pub result: record::Completion<Validation>,
    pub superseded: bool,
    // Per-call timing cannot reconstruct the original monotonic deadline
    // after a wall-clock step between the author and the reviewer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub operation_expired: bool,
    pub revision_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assessment_sha256: Option<String>,
}

impl Completion {
    pub(super) fn new(
        review: &Review,
        id: &str,
        reply: ReadOnlyReply,
        elapsed_ms: u64,
        settled_ms: u64,
        operation_expired: bool,
    ) -> Result<Self, Error> {
        let mut done = Self {
            id: id.into(),
            result: record::Completion {
                elapsed_ms,
                settled_ms,
                status: reply.status,
                observation: reply.observation,
                preflight_confirmed: reply.preflight_confirmed,
                message: reply.message,
                validation: Validation::Failed,
            },
            superseded: !review.current(),
            operation_expired,
            revision_sha256: None,
            assessment_sha256: None,
        };
        let effect = done.evaluate(review)?;
        done.result.validation = effect.validation;
        done.revision_sha256 = effect.revision.map(|r| r.sha256);
        done.assessment_sha256 = done.assessment_hash(review, effect.reply.as_ref())?;
        Ok(done)
    }

    // Bind the exact request, provenance and raw observation as well as
    // the verified outcome. A swap between identical-looking plans fails.
    fn assessment_hash(
        &self,
        review: &Review,
        reply: Option<&Reply>,
    ) -> Result<Option<String>, Error> {
        if !matches!(reply, Some(Reply::Assessment(_))) {
            return Ok(None);
        }

        let turn = review.pending().ok_or_else(damaged)?;
        hash(&(
            1,
            &review.source,
            turn.revision,
            &review.latest().sha256,
            &turn.intent,
            &self.result,
        ))
        .map(Some)
    }

    fn evaluate(&self, review: &Review) -> Result<Effect, Error> {
        let turn = review
            .pending()
            .filter(|t| t.id() == self.id && t.mark != Some(Mark::Lost))
            .ok_or_else(damaged)?;
        let inputs = &turn.intent.inputs;

        if !self.result.consistent(&inputs.settings.runtime) {
            return Err(damaged());
        }

        let (validation, mut reply) = match &self.result.message {
            Ok(s) => contract::validate(review, inputs.role, s),
            Err(_) => (Validation::Failed, None),
        };

        if turn.mark == Some(Mark::Cancel) || self.superseded || turn.expired(self) {
            reply = None;
        }

        let revision = match &reply {
            Some(Reply::Revision { plan, .. }) if validation == Validation::Revision => {
                let parent = review.latest();
                let mut corrections = parent.corrections.clone();
                corrections.extend_from_slice(&review.clarifications);
                corrections.push(inputs.message.clone());
                Some(Revision::new(
                    &review.source,
                    Some(parent),
                    corrections,
                    *plan.0.clone(),
                )?)
            }
            _ => None,
        };

        Ok(Effect {
            validation,
            reply,
            revision,
        })
    }
}

struct Effect {
    validation: Validation,
    reply: Option<Reply>,
    revision: Option<Revision>,
}

pub(super) struct Turn {
    pub revision: usize,
    pub intent: Intent,
    pub mark: Option<Mark>,
    pub completion: Option<Completion>,
    pub reply: Option<Reply>,
}

impl Turn {
    pub fn id(&self) -> &str {
        &self.intent.inputs.id
    }

    pub fn held(&self) -> bool {
        self.completion.is_none() && self.mark != Some(Mark::Account)
    }

    pub fn expired(&self, done: &Completion) -> bool {
        done.operation_expired
            || done
                .result
                .late(self.intent.accepted_ms, self.intent.deadline_ms)
    }
}

impl Review {
    pub fn check_turn(&self, role: Role) -> Result<(), Error> {
        self.writable()?;

        if self.pending().is_some() {
            return Err(invalid(
                "a review call is pending. Reload to check settlement",
            ));
        }

        if self.rounds.open() {
            return Err(invalid(
                "a perspectives round is pending. Reload to check settlement",
            ));
        }

        if self.preparations.blocks(self.offline) {
            return Err(invalid(
                "an evaluator is being prepared. Reload to check settlement",
            ));
        }

        if role == Role::Change && self.approved() {
            return Err(invalid(
                "withdraw the approval before requesting a correction",
            ));
        }

        if role == Role::Methodology {
            if self.approved() {
                return Err(invalid(
                    "withdraw the approval before requesting methodology review",
                ));
            }

            if self.assessment(self.number()).is_some() {
                return Err(invalid(
                    "this revision already has a methodology review. Use method to read it or change to revise the design",
                ));
            }
        }

        Ok(())
    }

    /// A reply that settled first, or an earlier cancellation, is a
    /// refusal to report. Only replay may call an impossible stored
    /// transition damaged history.
    pub(super) fn check_cancel(&self, id: &str) -> Result<(), Error> {
        let Some(turn) = self.pending().filter(|t| t.id() == id) else {
            return Err(invalid(
                "review call already settled. Reload to read the reply",
            ));
        };

        match turn.mark {
            None => Ok(()),
            Some(Mark::Cancel) => Err(invalid(
                "cancellation already recorded. Reload to check settlement",
            )),
            Some(_) => Err(invalid("review call was lost. Reload and account for it")),
        }
    }

    pub(super) fn begin(&mut self, intent: Intent, legacy: bool) -> Result<(), Error> {
        if !legacy && intent.inputs.settings.profile.is_empty() {
            return Err(super::super::settings::unbound());
        }

        if self.pending().is_some()
            || (intent.inputs.role != Role::Ask && self.approved())
            || (intent.inputs.role == Role::Methodology && self.assessment(self.number()).is_some())
            || self.turns.iter().any(|t| t.id() == intent.inputs.id)
            || !intent.consistent(self, legacy)?
        {
            return Err(damaged());
        }

        if intent.inputs.role == Role::Methodology {
            self.skipped = None;
        }

        self.turns.push(Turn {
            revision: self.number(),
            intent,
            mark: None,
            completion: None,
            reply: None,
        });
        Ok(())
    }

    pub(super) fn mark(&mut self, id: &str, kind: Mark) -> Result<(), Error> {
        let turn = self
            .turns
            .last_mut()
            .filter(|t| t.id() == id && t.held())
            .ok_or_else(damaged)?;

        match (turn.mark, kind) {
            (None, Mark::Cancel | Mark::Lost)
            | (Some(Mark::Cancel), Mark::Lost)
            | (Some(Mark::Lost), Mark::Account) => turn.mark = Some(kind),
            _ => return Err(damaged()),
        }

        Ok(())
    }

    pub(super) fn complete(&mut self, done: Completion) -> Result<(), Error> {
        let effect = done.evaluate(self)?;

        if effect.validation != done.result.validation
            || effect.revision.as_ref().map(|r| &r.sha256) != done.revision_sha256.as_ref()
            || done.assessment_hash(self, effect.reply.as_ref())? != done.assessment_sha256
        {
            return Err(damaged());
        }

        let turn = self.turns.last_mut().ok_or_else(damaged)?;

        match &effect.reply {
            Some(Reply::Clarification { .. }) => {
                self.clarifications.push(turn.intent.inputs.message.clone())
            }
            Some(Reply::Unchanged { .. } | Reply::Revision { .. }) => self.clarifications.clear(),
            _ => {}
        }

        if let Some(revision) = effect.revision {
            self.changes.push(revision);
            self.skipped = None;
        }

        turn.reply = effect.reply;
        turn.completion = Some(done);
        Ok(())
    }
}
