//! One authorized preparation. It names the exact approval it came from,
//! has at most one attempt per assignment and never changes after settlement.

mod replay;

use serde::{Deserialize, Serialize};

use super::{
    super::{
        Error, Review,
        attempt::{Attempt, Exposure},
        invalid,
    },
    basis::{Basis, Loss},
    contract::{Assignment, Draft, Refusal, Reply, Request, Validation},
    generated::{self, Products, Stage},
    inputs::Inputs,
};
use crate::experiment::{
    investigation::research::FailureKind,
    planning::{Grant, digest, hash, record::Stop},
    worker::ReadOnlyReply,
};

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
    pub version: u32,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub products: Option<Products>,
}

impl Record {
    pub fn second(&self) -> Option<&Attempt<Validation>> {
        self.products.as_ref()?.second.as_ref()
    }

    pub fn next(&self) -> Option<usize> {
        if self.stop.is_some() || self.retired.is_some() {
            None
        } else if self.attempt.is_none() {
            Some(0)
        } else if self.inputs.stage() == Some(Stage::Both) && self.second().is_none() {
            Some(1)
        } else {
            None
        }
    }

    pub fn outstanding(&self) -> bool {
        self.attempt
            .iter()
            .chain(self.second())
            .any(|a| a.completion.is_none())
    }

    pub fn held(&self) -> bool {
        self.stop != Some(Stop::Accounted) && (self.outstanding() || self.next().is_some())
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

    #[cfg(test)]
    pub fn begin(&mut self, now: u64) -> Result<(), Error> {
        self.begin_at(0, now)
    }

    pub fn begin_at(&mut self, index: usize, now: u64) -> Result<(), Error> {
        if self.next() != Some(index) || now >= self.deadline_ms {
            return Err(damaged());
        }

        if index == 0 {
            self.attempt = Some(Attempt::begin(&self.inputs.settings.runtime, now));
        } else {
            let second = self.inputs.settings.reviewer.as_ref().ok_or_else(damaged)?;
            self.products.as_mut().ok_or_else(damaged)?.second =
                Some(Attempt::begin(&second.runtime, now));
        }

        Ok(())
    }

    pub fn sent(&mut self, index: usize, now: u64) -> Result<(), Error> {
        if self.stop.is_some() {
            return Err(damaged());
        }

        let attempt = self.open(index)?;

        if attempt.sent_ms.is_some() {
            return Err(damaged());
        }

        attempt.sent_ms = Some(now);
        Ok(())
    }

    /// Keep every reply. Only one that settled in time, under a grant and an
    /// approval that both still stood, can be offered as the current draft.
    #[cfg(test)]
    pub fn complete(
        &mut self,
        request: &Request,
        reply: ReadOnlyReply,
        timing: Timing,
        loss: Option<Loss>,
    ) -> Result<(), Error> {
        self.complete_at(0, request, reply, timing, loss)
    }

    pub fn complete_at(
        &mut self,
        index: usize,
        request: &Request,
        reply: ReadOnlyReply,
        timing: Timing,
        loss: Option<Loss>,
    ) -> Result<(), Error> {
        self.verify_at(index, request)?;
        let deadline = self.deadline_ms;

        if let (None, Some(reason)) = (self.retired, loss) {
            self.retired = Some(Retired {
                at_ms: timing.now,
                reason,
            });

            if self.version >= 3 {
                self.stop = self.stop.or(Some(Stop::Cancelled));
            }
        }

        let stopped = self.stop.is_some();
        let retired = self.retired.is_some();
        let attempt = self.open(index)?;
        let validation = judge(request, &reply.message);
        let expired = attempt.complete(reply, validation, timing.elapsed_ms, timing.now, deadline)
            || timing.expired;
        attempt.late = stopped || retired || expired;

        if expired && !stopped {
            self.stop = Some(Stop::Expired);
        }

        if request.role == Assignment::Evaluator {
            self.draft = self.digests(request)?;
        } else {
            self.generated_artifacts(request)?;
        }

        if self.products.is_some() {
            let receipt = self.receipt(index)?;
            self.products.as_mut().ok_or_else(damaged)?.receipts[index] = receipt;
        }

        Ok(())
    }

    fn open(&mut self, index: usize) -> Result<&mut Attempt<Validation>, Error> {
        let attempt = match index {
            0 => self.attempt.as_mut(),
            1 => self.products.as_mut().and_then(|p| p.second.as_mut()),
            _ => None,
        };

        attempt
            .filter(|a| a.completion.is_none())
            .ok_or_else(damaged)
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
        if matches!(
            self.inputs.stage(),
            Some(Stage::Design | Stage::Controls | Stage::Validate)
        ) {
            return None;
        }

        let text = self.message()?.as_ref().ok()?;
        Some(self.rebuild(review).ok()?.validate(text))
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

    /// A checked author can start before it is allowed to see the request.
    /// A reply cannot stand in for a timely delivery receipt.
    pub(super) fn delivered(&self) -> bool {
        self.attempt.as_ref().is_some_and(|attempt| {
            let Some(completion) = &attempt.completion else {
                return false;
            };
            attempt.sent_ms.is_some_and(|sent| {
                (attempt.started_ms..=completion.settled_ms).contains(&sent)
                    && sent < self.deadline_ms
            })
        })
    }

    pub fn exposure(&self) -> Exposure {
        Exposure::of(self.attempt.as_ref())
    }

    pub(super) fn submission_digest(&self) -> Result<String, Error> {
        hash(&(
            self.version,
            &self.basis,
            &self.inputs,
            &self.grant,
            &self.attempt,
        ))
    }

    fn digests(&self, request: &Request) -> Result<Option<Digests>, Error> {
        if request.role != Assignment::Evaluator {
            return Ok(None);
        }

        let Some(Ok(text)) = self.message() else {
            return Ok(None);
        };
        let Ok(Reply::Evaluator(draft)) = request.validate(text) else {
            return Ok(None);
        };

        Ok(Some(Digests {
            version: self.version,
            source_sha256: digest(draft.source.as_bytes()),
            submission_sha256: self.submission_digest()?,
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
    message
        .as_ref()
        .map_or(Validation::Failed, |text| generated::judge(request, text))
}

pub(super) fn unsettled() -> Error {
    invalid("no unsettled evaluator preparation to account for. Reopen the plan")
}

pub(super) fn damaged() -> Error {
    invalid(
        "damaged evaluator record. Preserve the private history. The plan and its approval are unaffected",
    )
}
