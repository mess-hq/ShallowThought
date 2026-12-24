//! One authorized preparation. It names the exact approval it came from,
//! has at most one attempt and never changes after that attempt settles.

use serde::{Deserialize, Serialize};

use super::{
    super::{
        Error, Review,
        attempt::{Attempt, Exposure},
        invalid,
    },
    basis::{Basis, Loss},
    contract::{Draft, GRANT, Refusal, Reply, Request, SCHEMA, Validation},
};
use crate::experiment::{
    definition::agents::Need,
    investigation::research::FailureKind,
    planning::{Grant, Settings, digest, hash, hex, record::Stop},
    worker::ReadOnlyReply,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    pub id: String,
    pub number: i64,
    pub stdin_sha256: String,
    pub schema_sha256: String,
    pub settings: Settings,
}

impl Inputs {
    pub fn new(
        id: String,
        number: i64,
        request: &Request,
        settings: Settings,
    ) -> Result<Self, Error> {
        Ok(Self {
            id,
            number,
            stdin_sha256: hash(request)?,
            schema_sha256: digest(SCHEMA.as_bytes()),
            settings,
        })
    }

    pub fn grant(&self, basis: &Basis) -> Result<Grant, Error> {
        Ok(Grant {
            name: GRANT.into(),
            inputs_sha256: hash(&(basis, self))?,
        })
    }
}

/// When the owner saw that the approval had ended. A later withdrawal
/// leaves a settled record alone and is derived on reading instead.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Retired {
    pub at_ms: u64,
    pub reason: Loss,
}

/// Identifies bytes. It says nothing about what the program does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Digests {
    version: u32,
    /// The decoded source alone, so any SHA-256 tool gives the same value.
    pub source_sha256: String,
    /// The approval, grant, author, attempt and complete reply together.
    pub submission_sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub version: u32,
    pub basis: Basis,
    pub inputs: Inputs,
    pub grant: Grant,
    pub owner: String,
    pub build: String,
    pub accepted_ms: u64,
    pub deadline_ms: u64,
    pub attempt: Option<Attempt<Validation>>,
    pub draft: Option<Digests>,
    pub stop: Option<Stop>,
    pub retired: Option<Retired>,
}

impl Record {
    pub fn outstanding(&self) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|a| a.completion.is_none())
    }

    pub fn held(&self) -> bool {
        self.stop != Some(Stop::Accounted)
            && (self.outstanding() || (self.attempt.is_none() && self.stop.is_none()))
    }

    /// A fresh confirmation starts a successor, which closes an abandoned
    /// admission before taking the slot. Only an attempt needs accounting.
    pub fn blocks(&self, offline: bool) -> bool {
        self.held() && (!offline || self.outstanding())
    }

    /// Without its owner nothing more starts. An open attempt may have been
    /// billed, so a person has to account for it.
    pub fn interrupted(&self) -> Option<Stop> {
        if self.outstanding() {
            Some(Stop::Uncertain)
        } else if self.held() {
            Some(Stop::Interrupted)
        } else {
            self.stop
        }
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        if !self.held() {
            return Err(invalid(
                "this preparation already settled. Reload to read it",
            ));
        }

        if self.stop.is_some() {
            return Err(invalid(
                "this preparation is already stopping. Reload to check",
            ));
        }

        self.stop = Some(Stop::Cancelled);
        Ok(())
    }

    /// The approval ended while the owner still held this work. An attempt
    /// that has begun stays open until its process is accounted for.
    pub fn retire(&mut self, reason: Loss, at_ms: u64) -> Result<(), Error> {
        if !self.held() || self.retired.is_some() {
            return Err(damaged());
        }

        self.retired = Some(Retired { at_ms, reason });
        self.stop = self.stop.or(Some(Stop::Cancelled));
        Ok(())
    }

    pub fn account(&mut self) -> Result<(), Error> {
        if self.stop != Some(Stop::Uncertain) || !self.outstanding() {
            return Err(unsettled());
        }

        self.stop = Some(Stop::Accounted);
        Ok(())
    }

    pub fn begin(&mut self, now: u64) -> Result<(), Error> {
        if self.attempt.is_some() || self.stop.is_some() || now >= self.deadline_ms {
            return Err(damaged());
        }

        self.attempt = Some(Attempt::begin(&self.inputs.settings.runtime, now));
        Ok(())
    }

    pub fn sent(&mut self, now: u64) -> Result<(), Error> {
        if self.stop.is_some() {
            return Err(damaged());
        }

        let attempt = self.open()?;

        if attempt.sent_ms.is_some() {
            return Err(damaged());
        }

        attempt.sent_ms = Some(now);
        Ok(())
    }

    /// Keep every reply. Only one that settled in time, under a grant and an
    /// approval that both still stood, can be offered as the current draft.
    pub fn complete(
        &mut self,
        request: &Request,
        reply: ReadOnlyReply,
        timing: Timing,
        loss: Option<Loss>,
    ) -> Result<(), Error> {
        let deadline = self.deadline_ms;

        if let (None, Some(reason)) = (self.retired, loss) {
            self.retired = Some(Retired {
                at_ms: timing.now,
                reason,
            });
        }

        let stopped = self.stop.is_some();
        let retired = self.retired.is_some();
        let attempt = self.open()?;
        let validation = judge(request, &reply.message);
        let expired = attempt.complete(reply, validation, timing.elapsed_ms, timing.now, deadline)
            || timing.expired;
        attempt.late = stopped || retired || expired;

        if expired && !stopped {
            self.stop = Some(Stop::Expired);
        }

        self.draft = self.digests(request)?;
        Ok(())
    }

    fn open(&mut self) -> Result<&mut Attempt<Validation>, Error> {
        self.attempt
            .as_mut()
            .filter(|a| a.completion.is_none())
            .ok_or_else(damaged)
    }

    /// Everything the record can establish about itself.
    pub fn check(&self) -> Result<(), Error> {
        if self.version != 1 {
            return Err(invalid(
                "unsupported evaluator record version. Use the tho build that wrote it",
            ));
        }

        let inputs = &self.inputs;
        let settings = &inputs.settings;
        let stopped = self.stop.is_some() || self.retired.is_some();

        let sound = inputs
            .id
            .strip_prefix("prepare-")
            .is_some_and(|id| hex(id, 32))
            && inputs.number >= 1
            && settings.consistent(Need::Planner, false)
            && inputs.schema_sha256 == digest(SCHEMA.as_bytes())
            && self.grant == inputs.grant(&self.basis)?
            && !self.owner.is_empty()
            && !self.build.is_empty()
            && self.deadline_ms.checked_sub(self.accepted_ms) == settings.seconds.checked_mul(1000)
            && self.attempt.as_ref().is_none_or(|attempt| {
                attempt.consistent(&settings.runtime, self.accepted_ms, self.deadline_ms)
                    && (attempt.completion.is_none() || attempt.late == stopped)
            })
            && match self.stop {
                Some(Stop::Uncertain | Stop::Accounted) => self.outstanding(),
                Some(Stop::Interrupted) => self.attempt.is_none(),
                Some(Stop::Cancelled | Stop::Expired) => true,
                None => self.retired.is_none() || self.message().is_some(),
            };

        if sound { Ok(()) } else { Err(damaged()) }
    }

    /// Rebuild the request from the approved plan and judge the reply again,
    /// independent of today's settings and of whether the approval stands.
    pub fn belongs(&self, review: &Review) -> Result<(), Error> {
        let request = Request::new(review, self.basis.revision).ok_or_else(damaged)?;

        let judged = self
            .attempt
            .as_ref()
            .and_then(|a| a.completion.as_ref())
            .is_none_or(|done| done.validation == judge(&request, &done.message));

        if self.basis.recorded(review)
            && self.inputs.stdin_sha256 == hash(&request)?
            && judged
            && self.draft == self.digests(&request)?
        {
            Ok(())
        } else {
            Err(damaged())
        }
    }

    pub fn message(&self) -> Option<&Result<String, FailureKind>> {
        self.attempt
            .as_ref()?
            .completion
            .as_ref()
            .map(|done| &done.message)
    }

    /// The checked reply, or why it was refused. Nothing if none arrived.
    pub fn reply(&self, review: &Review) -> Option<Result<Reply, Refusal>> {
        let text = self.message()?.as_ref().ok()?;
        Some(Request::new(review, self.basis.revision)?.validate(text))
    }

    pub fn evaluator(&self, review: &Review) -> Option<Box<Draft>> {
        match self.reply(review)?.ok()? {
            Reply::Evaluator(draft) => Some(draft),
            Reply::Inability { .. } => None,
        }
    }

    /// Settled in time under a live grant and approval.
    pub fn counted(&self) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|a| a.completion.is_some() && !a.late)
    }

    pub fn exposure(&self) -> Exposure {
        Exposure::of(self.attempt.as_ref())
    }

    fn digests(&self, request: &Request) -> Result<Option<Digests>, Error> {
        let Some(Ok(text)) = self.message() else {
            return Ok(None);
        };
        let Ok(Reply::Evaluator(draft)) = request.validate(text) else {
            return Ok(None);
        };

        Ok(Some(Digests {
            version: 1,
            source_sha256: digest(draft.source.as_bytes()),
            submission_sha256: hash(&(1, &self.basis, &self.inputs, &self.grant, &self.attempt))?,
        }))
    }
}

/// How one attempt ended, by the owner's clocks.
#[derive(Clone, Copy)]
pub(super) struct Timing {
    pub elapsed_ms: u64,
    pub now: u64,
    pub expired: bool,
}

fn judge<E>(request: &Request, message: &Result<String, E>) -> Validation {
    message.as_ref().map_or(Validation::Failed, |text| {
        Validation::of(&request.validate(text))
    })
}

pub(super) fn unsettled() -> Error {
    invalid("no unsettled evaluator preparation to account for. Reopen the plan")
}

pub(super) fn damaged() -> Error {
    invalid(
        "damaged evaluator record. Preserve the private history. The plan and its approval are unaffected",
    )
}
