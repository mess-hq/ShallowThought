//! A blind digest identifies a disclosure, never the proposal it reviews.
//! Rebuild the private association from the exact successful assignment.

use serde::{Deserialize, Serialize};

use super::super::{Action, Product, Stage};
use super::{
    Assessment, Basis, Error, History, Proposed, Record, Request, Review, damaged, invalid,
};
use crate::experiment::planning::{Settings, digest, hash};

const PREVIEW_MS: u64 = 300_000;

pub enum GrantUse {
    Fresh,
    Recorded,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authority {
    pub rule: u32,
    pub issued_ms: u64,
    pub control: String,
    pub attempt: usize,
    pub receipt_sha256: String,
    pub suite_sha256: String,
    pub mapping_sha256: String,
    pub blind_sha256: String,
    pub overlaps: Vec<String>,
}

impl Authority {
    pub fn derive(
        review: &Review,
        prior: &[Record],
        basis: &Basis,
        settings: &Settings,
        issued_ms: u64,
        usage: GrantUse,
    ) -> Result<(Self, Request), Error> {
        let history = History::of(prior, basis);
        let proposal = history.proposal(review)?;
        let assessment = Assessment::derive(&history, &proposal)?;

        // A v4 grant could predate the input minimum. Verify every original
        // condition without applying today's spending rule to past work.
        let eligible = match usage {
            GrantUse::Fresh => assessment.can_request(),
            GrantUse::Recorded => assessment.decision.unresolved(),
        };

        if !eligible {
            return Err(invalid(
                "no new control review is available. Type evaluator checks",
            ));
        }

        let control = history.controls.ok_or_else(damaged)?;
        let attempt = usize::from(control.inputs.stage() == Some(Stage::Both));
        let model = settings.runtime.live().ok_or_else(damaged)?.model;
        let grant = Self {
            rule: 1,
            issued_ms,
            control: control.inputs.id.clone(),
            attempt,
            receipt_sha256: control.receipt(attempt)?.ok_or_else(damaged)?,
            suite_sha256: digest(proposal.suite.as_bytes()),
            mapping_sha256: hash(&proposal.private)?,
            blind_sha256: proposal.private.blind_sha256,
            overlaps: super::recipient::overlaps(prior, basis, model),
        };

        Ok((grant, Request::review(proposal.blind)?))
    }

    pub fn expires_ms(&self) -> u64 {
        self.issued_ms.saturating_add(PREVIEW_MS)
    }

    pub fn current(&self, now: u64) -> bool {
        (self.issued_ms..self.expires_ms()).contains(&now)
    }
}

impl History<'_> {
    pub fn proposal(&self, review: &Review) -> Result<Proposed, Error> {
        let record = self.controls.ok_or_else(|| {
            invalid("no successful control proposal for this approval. Type evaluator checks")
        })?;
        let original = Request::new(review, record.basis.revision).ok_or_else(damaged)?;
        let request = self.request(original, Stage::Controls)?;
        let index = usize::from(record.inputs.stage() == Some(Stage::Both));
        record.verify_at(index, &request)?;

        let completion = record
            .control_attempt()
            .filter(|a| !a.late)
            .and_then(|a| a.completion.as_ref())
            .ok_or_else(damaged)?;
        let text = completion.message.as_ref().map_err(|_| damaged())?;

        match Product::read(&request, text) {
            Ok(Product::Controls(p)) if Some(&p.private) == record.proposed() => Ok(p),
            _ => Err(damaged()),
        }
    }
}

impl Review {
    /// A local hold or a settled decision never needs a provider,
    /// even if the author's profile no longer exists on this machine.
    pub fn validation_action(&self) -> Result<Action, Error> {
        let basis = self.preparation_basis()?;
        let history = History::of(&self.preparations.list, &basis);
        let proposal = history.proposal(self)?;

        if !Assessment::derive(&history, &proposal)?.can_request() {
            return Ok(Action::Read);
        }

        Request::review(proposal.blind)?;
        Ok(Action::Preview(Stage::Validate))
    }
}
