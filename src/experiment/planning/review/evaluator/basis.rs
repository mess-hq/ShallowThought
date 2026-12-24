//! The approval that a preparation came from, and why it may have ended.

use serde::{Deserialize, Serialize};

use super::super::{
    Review, Source,
    decision::{Action, Approved, Unavailable},
    method::AssessmentId,
};

/// The complete approval. Reapproving the same bytes makes a new decision,
/// so work for the old one can never match again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Basis {
    pub source: Source,
    pub revision: usize,
    pub plan_sha256: String,
    pub assessment: AssessmentId,
    pub decision: String,
    pub decision_sha256: String,
    pub review_flag: bool,
    pub evaluator_review_required: bool,
}

impl Basis {
    pub fn of(approved: &Approved<'_>) -> Self {
        Self {
            source: approved.source.clone(),
            revision: approved.decision.revision,
            plan_sha256: approved.revision.sha256.clone(),
            assessment: approved.assessment.clone(),
            decision: approved.decision.id.clone(),
            decision_sha256: approved.decision_sha256.into(),
            review_flag: approved.review_flag,
            evaluator_review_required: approved.evaluator_review_required,
        }
    }

    /// Why this approval no longer stands. Derived on every read, because
    /// an edit or a newer request retires it without writing anything here.
    pub fn loss(&self, review: &Review) -> Option<Loss> {
        Some(match review.handoff() {
            Ok(now) if Self::of(&now) == *self => return None,
            Ok(_) | Err(Unavailable::Legacy) => Loss::Reapproved,
            Err(Unavailable::Withdrawn | Unavailable::Unapproved | Unavailable::Pending) => {
                Loss::Withdrawn
            }
            Err(Unavailable::Historical) => Loss::Superseded,
            Err(Unavailable::Unknown(_)) => Loss::Unknown,
            Err(Unavailable::Unverified(_)) => Loss::Unverified,
        })
    }

    // The decision still has to be on record, whatever happened after it.
    pub fn recorded(&self, review: &Review) -> bool {
        self.source == review.source
            && review
                .revision(self.revision)
                .is_some_and(|r| r.sha256 == self.plan_sha256)
            && review
                .assessment(self.revision)
                .is_some_and(|a| a.id == self.assessment)
            && review.decisions.iter().any(|(decision, link)| {
                decision.id == self.decision
                    && link.sha256 == self.decision_sha256
                    && decision.revision == self.revision
                    && decision.plan_sha256 == self.plan_sha256
                    && decision.action
                        == Action::Approve {
                            review_flag: self.review_flag,
                            evaluator_review_required: self.evaluator_review_required,
                            assessment: Some(self.assessment.clone()),
                        }
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Loss {
    Withdrawn,
    Reapproved,
    Superseded,
    Unknown,
    Unverified,
    Preparation,
}

impl Loss {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Withdrawn => "its approval was withdrawn",
            Self::Reapproved => "its approval was withdrawn and a later decision replaced it",
            Self::Superseded => {
                "the draft was edited or a newer planning request replaced this plan"
            }
            Self::Unknown => "the latest planning request cannot be confirmed",
            Self::Unverified => "the review history cannot be verified",
            Self::Preparation => "the evaluator preparation history cannot be verified",
        }
    }
}
