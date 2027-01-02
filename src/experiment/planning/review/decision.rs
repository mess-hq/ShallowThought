//! A local human decision settles the research design only. There is no
//! conversion from an approved revision to a campaign or execution grant.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    Error, Link, Position, Review, Revision, Role, Source, Stamp, damaged, invalid,
    journal::{self, Entry},
    method::{AssessmentId, Outcome},
    stale,
};
use crate::experiment::{planning::hex, store};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::experiment) enum Choice {
    Approve,
    Withdraw,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Action {
    Approve {
        review_flag: bool,
        evaluator_review_required: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        assessment: Option<AssessmentId>,
    },
    Withdraw {
        approval: String,
        approval_sha256: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Decision {
    pub actor: Actor,
    pub id: String,
    pub decided_ms: u64,
    pub revision: usize,
    pub plan_sha256: String,
    pub action: Action,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Actor {
    LocalHuman,
}

pub(in crate::experiment) struct Confirmation {
    pub(super) stamp: Stamp,
    pub(super) action: Action,
    // A desktop request is bookmarked before the owner admits it.
    pub(super) desktop: bool,
}

impl Confirmation {
    pub fn commit(self, home: &Path) -> Result<String, Error> {
        let proposal = self.stamp.source.proposal.clone();
        journal::append(home, &proposal, |review, db| {
            self.check(review, db)?;
            let id = format!("decision-{}", store::random_id(db)?);
            let decision = Decision {
                actor: Actor::LocalHuman,
                id: id.clone(),
                decided_ms: store::now_ms()?,
                revision: review.number(),
                plan_sha256: review.latest().sha256.clone(),
                action: self.action,
            };
            Ok((Entry::Decision(decision), id))
        })
    }

    pub(super) fn on_desktop(mut self) -> Self {
        self.desktop = true;
        self
    }

    fn check(&self, review: &Review, db: &rusqlite::Connection) -> Result<(), Error> {
        if self.desktop {
            review.check_desktop(db)?;
        }

        if !review.current() || self.stamp != review.stamp() || !review.permits(&self.action, false)
        {
            return Err(stale());
        }

        Ok(())
    }
}

/// A snapshot of the verified head, including its exact constraints,
/// outstanding permissions, source and local decision. It reports status
/// and authorizes nothing by itself. A consumer that commits later work
/// derives the review again inside the transaction that records its own
/// intent, compares the decision, plan and assessment identities and
/// stores them there.
/// A draft edit or newer request retires an approval without an event,
/// so that stored link is the only evidence it stood at admission.
pub(in crate::experiment) struct Approved<'a> {
    pub source: &'a Source,
    pub revision: &'a Revision,
    pub decision: &'a Decision,
    pub decision_sha256: &'a str,
    pub assessment: &'a AssessmentId,
    pub review_flag: bool,
    pub evaluator_review_required: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(in crate::experiment) enum Unavailable<'a> {
    #[error("review history could not be verified ({0})")]
    Unverified(&'a str),
    #[error("latest proposal unknown ({0})")]
    Unknown(&'a str),
    #[error("historical proposal")]
    Historical,
    #[error("correction pending")]
    Pending,
    #[error("awaiting review")]
    Unapproved,
    #[error("approval withdrawn")]
    Withdrawn,
    #[error("legacy approval without methodology review")]
    Legacy,
}

impl Review {
    /// Later work must call this again inside its own admission transaction.
    pub fn handoff(&self) -> Result<Approved<'_>, Unavailable<'_>> {
        let (decision, link) = self.receipt()?;
        let Action::Approve {
            evaluator_review_required,
            review_flag,
            assessment: Some(assessment),
        } = &decision.action
        else {
            return Err(Unavailable::Legacy);
        };

        if self.eligible().as_ref() != Some(assessment) {
            return Err(Unavailable::Unverified("methodology assessment changed"));
        }

        Ok(Approved {
            source: &self.source,
            revision: self.latest(),
            decision,
            decision_sha256: &link.sha256,
            assessment,
            review_flag: *review_flag,
            evaluator_review_required: *evaluator_review_required,
        })
    }

    /// A legacy decision still guards edits and can be withdrawn. Its
    /// existence alone does not qualify the design for handoff.
    pub(super) fn receipt(&self) -> Result<(&Decision, &Link), Unavailable<'_>> {
        if let Some(problem) = &self.problem {
            return Err(Unavailable::Unverified(problem));
        }

        match &self.position {
            Position::Current => {}
            Position::Historical => return Err(Unavailable::Historical),
            Position::Unknown(reason) => return Err(Unavailable::Unknown(reason)),
        }

        if self.revising() {
            return Err(Unavailable::Pending);
        }

        let (decision, link) = self
            .decisions
            .last()
            .filter(|(d, _)| d.revision == self.number())
            .ok_or(Unavailable::Unapproved)?;

        if !matches!(decision.action, Action::Approve { .. }) {
            return Err(Unavailable::Withdrawn);
        }

        Ok((decision, link))
    }

    pub fn confirm(&self, choice: Choice, review_flag: bool) -> Result<Confirmation, Error> {
        self.writable()?;

        if self.revising() {
            return Err(invalid(
                "a correction is pending. Wait for settlement and reload",
            ));
        }

        let action = match (choice, self.receipt()) {
            (Choice::Approve, Ok(_)) => return Err(invalid("this revision is already approved")),
            (Choice::Approve, Err(_)) => Action::Approve {
                review_flag,
                evaluator_review_required: self.source.review_required || review_flag,
                assessment: Some(self.eligible().ok_or_else(|| self.blocked())?),
            },
            (Choice::Withdraw, Ok((decision, link))) => Action::Withdraw {
                approval: decision.id.clone(),
                approval_sha256: link.sha256.clone(),
            },
            (Choice::Withdraw, Err(_)) => return Err(invalid("no current approval to withdraw")),
        };

        Ok(Confirmation {
            stamp: self.stamp(),
            action,
            desktop: false,
        })
    }

    pub(super) fn record(
        &mut self,
        decision: Decision,
        link: &Link,
        legacy: bool,
    ) -> Result<(), Error> {
        if !decision
            .id
            .strip_prefix("decision-")
            .is_some_and(|id| hex(id, 32))
            || decision.revision != self.number()
            || decision.plan_sha256 != self.latest().sha256
            || self.decisions.iter().any(|(d, _)| d.id == decision.id)
            || !self.permits(&decision.action, legacy)
        {
            return Err(damaged());
        }

        self.decisions.push((decision, link.clone()));
        Ok(())
    }

    pub(super) fn approved(&self) -> bool {
        self.decisions
            .last()
            .is_some_and(|(d, _)| matches!(d.action, Action::Approve { .. }))
    }

    fn revising(&self) -> bool {
        self.pending()
            .is_some_and(|t| t.intent.inputs.role == Role::Change)
    }

    fn blocked(&self) -> Error {
        match self.assessment(self.number()).map(|a| a.assessment.outcome) {
            Some(Outcome::RevisionNeeded) => invalid(
                "Methodology review blocks approval. See the method view for the required corrections",
            ),
            Some(Outcome::Clarification) => {
                invalid("A researcher decision is missing. The design needs clarification")
            }
            _ => invalid("Methodology review incomplete. Check method before approval"),
        }
    }

    // Replay checks the state at the event, independently of today's draft.
    fn permits(&self, action: &Action, legacy: bool) -> bool {
        if self.revising() {
            return false;
        }

        match action {
            Action::Approve {
                review_flag,
                evaluator_review_required,
                assessment,
            } => {
                !self.approved()
                    && *evaluator_review_required == (*review_flag || self.source.review_required)
                    && match assessment {
                        None => legacy,
                        Some(id) => !legacy && self.eligible().as_ref() == Some(id),
                    }
            }
            Action::Withdraw {
                approval,
                approval_sha256,
            } => {
                self.approved()
                    && self.decisions.last().is_some_and(|(d, link)| {
                        d.id == *approval && link.sha256 == *approval_sha256
                    })
            }
        }
    }
}
