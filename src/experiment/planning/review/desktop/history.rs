//! Receipts and replies belong to the revision on which they were made.
//! Only a verified replacement can introduce a comparison with its parent.

use super::super::{contract::Reply, decision::Action};
use super::{Mark, Review, Role, Section, Turn};
use crate::experiment::planning::desktop::charges;

#[derive(Debug)]
pub struct DecisionReceipt {
    pub id: String,
    pub sha256: String,
    pub decided_ms: u64,
    pub revision: usize,
    pub plan_sha256: String,
    pub action: ReceiptAction,
}

#[derive(Debug)]
pub enum ReceiptAction {
    Accepted {
        reviewer: Option<String>,
        assessment_sha256: Option<String>,
        review_required: bool,
        requested: bool,
    },
    Withdrawn {
        approval: String,
        approval_sha256: String,
    },
}

#[derive(Debug)]
pub struct RevisionChange {
    pub summary: String,
    pub corrections: Vec<String>,
    pub diff: String,
}

impl Review {
    pub(super) fn receipts(&self, n: usize) -> Vec<DecisionReceipt> {
        self.decisions
            .iter()
            .filter(|(d, _)| d.revision == n)
            .map(|(d, link)| {
                let action = match &d.action {
                    Action::Approve {
                        review_flag,
                        evaluator_review_required,
                        assessment,
                    } => ReceiptAction::Accepted {
                        reviewer: assessment.as_ref().map(|id| id.review.clone()),
                        assessment_sha256: assessment.as_ref().map(|id| id.sha256.clone()),
                        review_required: *evaluator_review_required,
                        requested: *review_flag,
                    },
                    Action::Withdraw {
                        approval,
                        approval_sha256,
                    } => ReceiptAction::Withdrawn {
                        approval: approval.clone(),
                        approval_sha256: approval_sha256.clone(),
                    },
                };

                DecisionReceipt {
                    id: d.id.clone(),
                    sha256: link.sha256.clone(),
                    decided_ms: d.decided_ms,
                    revision: d.revision,
                    plan_sha256: d.plan_sha256.clone(),
                    action,
                }
            })
            .collect()
    }

    pub(super) fn change(&self, n: usize) -> Option<RevisionChange> {
        let parent = self.revision(n.checked_sub(1)?)?;
        let revision = self.revision(n)?;
        let turn = self.turns.iter().find(|t| {
            t.completion
                .as_ref()
                .and_then(|c| c.revision_sha256.as_ref())
                == Some(&revision.sha256)
        })?;
        let Reply::Revision { summary, .. } = turn.reply.as_ref()? else {
            return None;
        };

        Some(RevisionChange {
            summary: summary.clone(),
            corrections: revision
                .corrections
                .get(parent.corrections.len()..)?
                .to_vec(),
            diff: self.diff(Some(n)),
        })
    }

    pub(super) fn reply(&self, n: usize) -> Option<Section> {
        let t = self
            .turns
            .iter()
            .rev()
            .find(|t| t.revision == n && t.intent.inputs.role == Role::Change)?;
        t.correction(self.offline)
    }

    pub(super) fn prior_review_may_cost(&self, n: usize) -> bool {
        self.turns.iter().any(|turn| {
            turn.revision == n
                && turn.intent.inputs.role == Role::Methodology
                && turn.unsent().is_none()
        })
    }

    pub(super) fn calls(&self, n: usize) -> Vec<Section> {
        let mut calls = Vec::new();

        for turn in self.turns.iter().filter(|t| t.revision == n) {
            turn.describe_call(self.offline, &mut calls);
        }

        calls
    }
}

impl Turn {
    pub(super) fn unsent(&self) -> Option<&'static str> {
        self.completion.as_ref()?.result.unsent()
    }

    fn describe_call(&self, offline: bool, calls: &mut Vec<Section>) {
        let i = &self.intent.inputs;

        let exposure = match self.unsent() {
            Some(reason) => reason.to_owned(),
            None => charges(self.completion.as_ref().map(|d| &d.result.observation)),
        };

        calls.push(Section::new(
            self.status(offline),
            &format!(
                "{} · {}\n{} · {}\n{exposure}",
                i.settings.profile,
                i.settings.runtime.description(),
                i.id,
                self.intent.grant.name
            ),
        ));

        if i.role == Role::Change {
            calls.push(Section::new("Requested change", &i.message));
            calls.extend(self.correction(offline));
        }
    }

    fn correction(&self, offline: bool) -> Option<Section> {
        if self.held()
            || self
                .completion
                .as_ref()
                .is_some_and(|c| c.revision_sha256.is_some())
        {
            return None;
        }

        if let Some(reason) = self.unsent() {
            return Some(Section::new("No replacement saved", reason));
        }

        Some(match &self.reply {
            Some(Reply::Clarification { question, why }) => Section::new(
                "Planner needs clarification",
                &format!(
                    "{question}\n{why}\nSupply the missing detail in a new change request. The plan is unchanged."
                ),
            ),
            Some(Reply::Unchanged { reason }) => Section::new("Plan unchanged", reason),
            Some(Reply::Revision { .. }) => Section::new(
                "Plan unchanged",
                "The planner returned the same plan. No new review was requested.",
            ),
            _ if self.mark == Some(Mark::Account) => Section::new(
                "Correction accounted for",
                "The outcome and cost remain unknown. No replacement was saved.",
            ),
            _ => Section::new("No replacement saved", &self.status(offline)),
        })
    }
}
