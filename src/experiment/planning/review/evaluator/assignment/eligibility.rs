//! The public match and any recorded assignment are independently readable.
//! Only today's handoff and the latest settled submission can make it current.

use super::super::basis::Loss;
use super::{CURRENT_POLICY, POLICY_V1, Record, Review, Target, Verified};
use crate::experiment::reviewed_controls::{Identity, Reviewed};

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub(in super::super) enum Obstacle {
    #[error("The preparation history cannot be verified")]
    Damaged,
    #[error("No saved preparation")]
    Missing,
    #[error("This preparation is unsettled")]
    Unsettled,
    #[error("Historical · {}", .0.describe())]
    Historical(Loss),
    #[error("A newer preparation replaced this one")]
    Replaced,
    #[error("This preparation has no timely, counted evaluator draft")]
    NoDraft,
    #[error("Cannot verify timely delivery of the author request. Inspect evaluator history")]
    Delivery,
    #[error("Generated controls are proposals, even after independent review")]
    Generated,
    #[error("The v1 author request did not bind this draft to a public contract")]
    Generic,
    #[error("No reviewed controls match this exact plan")]
    Unmatched,
    #[error("Today's public interface differs from the recorded author contract")]
    Changed,
    #[error("The reviewed public interface cannot be verified")]
    Invalid,
    #[error(
        "Cannot verify the saved assignment. Preserve the private history and inspect evaluator history"
    )]
    Evidence,
    #[error("Incompatible assignment policy. Earlier decisions are historical only")]
    Policy,
    #[error("No trusted private assignment for this submission")]
    Unassigned,
    #[cfg(test)]
    #[error("No matching simulated program for this submission")]
    Unscripted,
    #[error(
        "Only the reviewed Sweep #92 plan can use this runner. Other assignments remain available offline"
    )]
    Unsupported,
    #[error("No reviewed execution path for this saved draft")]
    Unavailable,
    #[error("Cannot size a complete reply. Qualification remains on hold")]
    Sizing,
    #[error(
        "Compact JSON with a final newline requires {required} bytes of stdout per trial · effective cap {effective} bytes · shortfall {shortfall} B. Qualification remains on hold"
    )]
    Output {
        required: u64,
        effective: u64,
        shortfall: u64,
    },
}

/// A match describes the plan, independently of the draft's eligibility.
pub(in super::super) enum PublicMatch<'a> {
    Absent,
    Invalid(&'static str),
    Changed(Identity),
    Matched(&'a Reviewed),
}

impl<'a> PublicMatch<'a> {
    pub fn resolve(record: &Record, entry: Option<&'a Reviewed>) -> Self {
        let Some(entry) = entry else {
            return Self::Absent;
        };

        match entry.verified() {
            Err(reason) => Self::Invalid(reason),
            Ok(active)
                if record
                    .inputs
                    .binding
                    .as_ref()
                    .is_some_and(|old| *old != active) =>
            {
                Self::Changed(active)
            }
            Ok(_) => Self::Matched(entry),
        }
    }
}

pub(in super::super) struct Assessment<'a> {
    pub record: Option<&'a Record>,
    pub catalog: PublicMatch<'static>,
    pub recorded: Option<&'a Verified>,
    pub target: Result<Target<'a>, Obstacle>,
}

impl<'a> Assessment<'a> {
    pub fn assigned(&self) -> Result<&'a Verified, Obstacle> {
        self.target.as_ref().map_err(|error| *error)?;
        self.recorded.ok_or(Obstacle::Unassigned)
    }
}

impl Review {
    pub(in super::super) fn applicability(&self, number: Option<usize>) -> Assessment<'_> {
        self.under_policy(number, CURRENT_POLICY)
    }

    /// A new policy may retire use without changing historical verification.
    pub(in super::super) fn under_policy(
        &self,
        number: Option<usize>,
        policy: u32,
    ) -> Assessment<'_> {
        let record = self.preparation(number);
        let catalog = record.map_or(PublicMatch::Absent, |r| {
            PublicMatch::resolve(r, self.controls_for(r))
        });
        let recorded = record.and_then(|r| self.preparations.assignments.get(r.inputs.number));
        let target = self.assignment_target(record, &catalog, recorded, policy);
        Assessment {
            record,
            catalog,
            recorded,
            target,
        }
    }

    /// This predicate is shared with fresh grant derivation. A numbered
    /// lookup can see a historical decision but cannot make it current.
    fn assignment_target<'a>(
        &'a self,
        record: Option<&'a Record>,
        catalog: &PublicMatch<'_>,
        recorded: Option<&Verified>,
        policy: u32,
    ) -> Result<Target<'a>, Obstacle> {
        if self.preparations.problem.is_some() {
            return Err(Obstacle::Damaged);
        }

        let record = record.ok_or(Obstacle::Missing)?;

        if let Some(loss) = record.basis.loss(self) {
            return Err(Obstacle::Historical(loss));
        }

        if self
            .preparation(None)
            .is_none_or(|r| r.inputs.id != record.inputs.id)
        {
            return Err(Obstacle::Replaced);
        }

        let target = Target::recorded(self, record)?;

        match catalog {
            PublicMatch::Absent => return Err(Obstacle::Unmatched),
            PublicMatch::Invalid(_) => return Err(Obstacle::Invalid),
            PublicMatch::Changed(_) => return Err(Obstacle::Changed),
            PublicMatch::Matched(_) => {}
        }

        if self.preparations.assignments.damaged {
            return Err(Obstacle::Evidence);
        }

        // For a new submission check the version this build can issue.
        // Retiring v1 must never create a decision already unusable on read.
        let supported = recorded.map_or(POLICY_V1, |assignment| assignment.policy);

        if supported != policy {
            return Err(Obstacle::Policy);
        }

        Ok(target)
    }
}
