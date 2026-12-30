//! Replay the exact role inputs from the prefix that existed at admission.
//! The current registry and current agent preferences play no part.

use super::generated::validation::Admission;
use super::{
    Attempt, Error, Record, Request, Review, Stage, Stop, Validation, damaged, digest,
    generated::Frozen, hash, invalid, judge,
};

impl Record {
    /// The owner must be able to account for an intact held row even when
    /// damage elsewhere prevents restoring the full approval.
    pub fn check(&self) -> Result<(), Error> {
        if !matches!(self.version, 1..=4) {
            return Err(invalid(
                "unsupported evaluator record version. Use the tho build that wrote it",
            ));
        }

        let inputs = &self.inputs;
        let settings = &inputs.settings;
        let stopped = self.stop.is_some() || self.retired.is_some();
        let sound = inputs.consistent(self.version, &self.basis)?
            && self.grant == inputs.grant(&self.basis)?
            && !self.owner.is_empty()
            && !self.build.is_empty()
            && self.deadline_ms.checked_sub(self.accepted_ms) == settings.seconds.checked_mul(1000)
            && self.attempt.as_ref().is_none_or(|attempt| {
                attempt.consistent(&settings.runtime, self.accepted_ms, self.deadline_ms)
                    && (self.version >= 3
                        || attempt.completion.is_none()
                        || attempt.late == stopped)
            })
            && self.products.is_some() == (self.version >= 3)
            && self.intact_products()?
            && match self.stop {
                Some(Stop::Uncertain | Stop::Accounted) => self.outstanding(),
                Some(Stop::Interrupted) => {
                    !self.outstanding()
                        && (self.attempt.is_none()
                            || (self.inputs.stage() == Some(Stage::Both)
                                && self.second().is_none()))
                }
                Some(Stop::Cancelled | Stop::Expired) => true,
                None => self.retired.is_none() || (self.version < 3 && self.message().is_some()),
            };

        if sound { Ok(()) } else { Err(damaged()) }
    }

    fn intact_products(&self) -> Result<bool, Error> {
        let Some(products) = &self.products else {
            return Ok(true);
        };
        let terms = self.inputs.generated.as_ref().ok_or_else(damaged)?;
        let stopped = self.stop.is_some();

        let valid = |attempt: &Attempt<Validation>| {
            (!attempt.late || stopped)
                && attempt
                    .sent_ms
                    .is_none_or(|at| (self.accepted_ms..self.deadline_ms).contains(&at))
        };

        if let Some(second) = self.second() {
            let reviewer = self.inputs.settings.reviewer.as_ref().ok_or_else(damaged)?;
            let first = self.attempt.as_ref().ok_or_else(damaged)?;

            if !second.consistent(&reviewer.runtime, self.accepted_ms, self.deadline_ms)
                || !valid(second)
                || (terms.parallel == 1 && first.completion.is_none())
            {
                return Ok(false);
            }
        }

        let timely = terms
            .validation
            .as_ref()
            .is_none_or(|v| v.current(self.accepted_ms));
        Ok(timely
            && (!products.settings_changed || stopped)
            && self.attempt.as_ref().is_none_or(valid)
            && products.receipts == [self.receipt(0)?, self.receipt(1)?])
    }

    pub(in super::super) fn receipt(&self, index: usize) -> Result<Option<String>, Error> {
        let attempt = if index == 0 {
            self.attempt.as_ref()
        } else {
            self.second()
        };

        attempt
            .filter(|a| a.completion.is_some())
            .map(|a| hash(&(&self.grant, &self.owner, &self.build, index, a)))
            .transpose()
    }

    pub fn belongs(&self, review: &Review) -> Result<(), Error> {
        self.verify_history(review, self.prefix(review)?)
    }

    pub fn verify_history(&self, review: &Review, prior: &[Record]) -> Result<(), Error> {
        let request = self.original(review, prior)?;
        self.verify_at(0, &request)?;

        if !self.basis.recorded(review)
            || !judged(&self.attempt, &request)
            || self.draft != self.digests(&request)?
        {
            return Err(damaged());
        }

        if let Some(products) = &self.products {
            let control = match self.inputs.stage() {
                Some(Stage::Both) => {
                    let second = request.clone().controls()?;
                    self.verify_at(1, &second)?;

                    if !judged(&products.second, &second) {
                        return Err(damaged());
                    }

                    Some(second)
                }
                Some(Stage::Controls) => Some(request.clone()),
                _ => None,
            };

            let proposed = control.as_ref().and_then(|r| self.proposed_mapping(r));

            let review = request
                .blind()
                .and_then(|blind| Some(Admission::read(blind, self.message()?.as_ref().ok()?)));

            if products.contract != Frozen::derive(self, &request)?
                || products.proposed != proposed
                || products.review != review
            {
                return Err(damaged());
            }
        }

        Ok(())
    }

    pub(in super::super) fn rebuild(&self, review: &Review) -> Result<Request, Error> {
        self.original(review, self.prefix(review)?)
    }

    fn prefix<'a>(&self, review: &'a Review) -> Result<&'a [Record], Error> {
        let n = usize::try_from(self.inputs.number).map_err(|_| damaged())?;
        review
            .preparations
            .list
            .get(..n.checked_sub(1).ok_or_else(damaged)?)
            .ok_or_else(damaged)
    }

    fn original(&self, review: &Review, prior: &[Record]) -> Result<Request, Error> {
        if let Some(terms) = &self.inputs.generated {
            return terms.recorded(review, &self.basis, prior, &self.inputs.settings);
        }

        let request = Request::recorded(
            review,
            self.basis.revision,
            self.version,
            self.inputs.binding.as_ref(),
        )?;

        match &self.inputs.correction {
            Some(change) => request.amend(prior, &self.basis, &change.instruction),
            None => Ok(request),
        }
    }

    /// Check the actual prompt and schema at the point of disclosure.
    pub fn verify_at(&self, index: usize, request: &Request) -> Result<(), Error> {
        let matched = match index {
            0 => {
                self.inputs.stdin_sha256 == hash(request)?
                    && self.inputs.schema_sha256 == digest(request.schema.as_bytes())
            }
            1 => self
                .inputs
                .generated
                .as_ref()
                .and_then(|g| g.second.as_ref())
                .ok_or_else(damaged)?
                .matches(request)?,
            _ => false,
        };

        if self.version != request.version
            || self.inputs.binding.as_ref() != request.binding()
            || self.inputs.correction.as_ref() != request.correction()
            || !matched
        {
            return Err(damaged());
        }

        Ok(())
    }
}

fn judged(attempt: &Option<Attempt<Validation>>, request: &Request) -> bool {
    attempt
        .as_ref()
        .and_then(|a| a.completion.as_ref())
        .is_none_or(|done| done.validation == judge(request, &done.message))
}
