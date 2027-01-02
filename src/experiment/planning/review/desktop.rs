//! One verified projection for the selected revision. Delivery, assessment
//! and acceptance are independent facts, including during a correction.

mod actions;
mod disclosure;
mod document;
mod history;

use super::{Error, Mark, Position, Review, Role, Turn, invalid, method::Outcome, stale};
use crate::experiment::planning::desktop::{Phase, Section, Selection};

pub use actions::{Actions, Decision, Target};
pub use disclosure::{FollowUp, ReviewDisclosure};
pub use document::{Assessment, Concern, Verdict};
pub use history::{DecisionReceipt, ReceiptAction, RevisionChange};

#[derive(Debug)]
pub struct Plan {
    pub revision: usize,
    pub latest: usize,
    pub sha256: String,
    pub source_sha256: String,
    pub method: Vec<Section>,
    pub measurements: Vec<Section>,
    pub details: Vec<Section>,
    pub assessment: Option<Assessment>,
    pub critique: Vec<Section>,
    pub change: Option<RevisionChange>,
    pub reply: Option<Section>,
    pub decisions: Vec<DecisionReceipt>,
    pub calls: Vec<Section>,
    pub prior_review_may_cost: bool,
    pub accepted: Option<String>,
    pub evaluator_review: &'static str,
    pub experiment_history: bool,
    pub actions: Actions,
}

impl Review {
    pub(in crate::experiment::planning) fn reading(
        &self,
        selection: Selection,
        follow_up: Option<&str>,
        standalone: bool,
    ) -> Result<(Phase, String, Plan), Error> {
        let requested = match selection {
            Selection::Latest => self.number(),
            Selection::Earlier(n) => n,
        };

        // Damage between opening the selector and reading the journal can
        // shorten the verified prefix without losing the original receipt.
        let n = requested.min(self.number());
        let revision = self.revision(n).ok_or_else(stale)?;
        let mut plan = self.document(n, revision)?;
        let mut status = self.status(n);

        if let Some(id) = follow_up.filter(|id| !self.received(id)) {
            status = unconfirmed(id);
            plan.actions =
                Actions::held("Keep the private history. Check delivery before taking any action.");
        } else if !standalone {
            plan.actions =
                Actions::held("Only standalone questions can be changed or accepted here.");
        } else if selection != Selection::Latest {
            plan.actions =
                Actions::held("Read-only history. Return to the latest plan to make a decision.");
        } else if !self.current() {
            status.1 = format!("Historical or unverified proposal. {}", status.1);
        }

        if n != requested {
            status.1 = format!(
                "Revision {requested} is unavailable. Showing verified revision {n} read-only. {}",
                status.1
            );
            plan.actions = Actions::held("Check the saved history before making a decision.");
        }

        Ok((status.0, status.1, plan))
    }

    fn status(&self, n: usize) -> (Phase, String) {
        if self.problem.is_some() || matches!(self.position, Position::Unknown(_)) {
            return unavailable(
                "Current history cannot be verified. Only verified records are shown.",
            );
        }

        if n == self.number()
            && let Some(turn) = self.pending()
        {
            return self.turn_progress(turn);
        }

        let Some(verified) = self.assessment(n) else {
            return self.missing_review(n);
        };

        match verified.assessment.outcome {
            Outcome::Supported => (Phase::Supported, "No blocking issues found".into()),
            Outcome::RevisionNeeded => (
                Phase::ChangesNeeded,
                "The reviewer found a blocking concern.".into(),
            ),
            Outcome::Clarification => (Phase::Clarification, verified.assessment.question.clone()),
        }
    }

    fn turn_progress(&self, turn: &Turn) -> (Phase, String) {
        if self.offline || turn.mark == Some(Mark::Lost) {
            return (
                Phase::Uncertain,
                format!(
                    "Delivery or cleanup is uncertain for {}. The call may have incurred charges. Check the process and cost before human accounting.",
                    turn.id()
                ),
            );
        }

        if turn.mark == Some(Mark::Cancel) {
            return (Phase::Cancelling, "Waiting for the attempt to stop.".into());
        }

        match turn.intent.inputs.role {
            Role::Methodology => (
                Phase::Reviewing,
                "Plan saved. Waiting for a fresh assessment of this method.".into(),
            ),
            Role::Change => (
                Phase::Changing,
                "Waiting for the planner. This revision stays in place until a replacement is saved.".into(),
            ),
            Role::Ask => (Phase::Changing, "Waiting for a reply about this plan.".into()),
        }
    }

    fn missing_review(&self, n: usize) -> (Phase, String) {
        let Some(turn) = self.methodology(n) else {
            return self.before_review(n);
        };

        if let Some(reason) = turn.unsent() {
            return unavailable(reason);
        }

        match (turn.mark, &turn.completion) {
            (Some(Mark::Account), _) => unavailable(
                "The lost review was accounted for. Its cost and result remain unknown.",
            ),
            (_, None) => self.turn_progress(turn),
            (Some(Mark::Cancel), _) => unavailable("The review attempt was cancelled."),
            (_, Some(done)) if turn.expired(done) => {
                unavailable("The review attempt missed the shared deadline.")
            }
            (_, Some(done)) if done.superseded => {
                unavailable("The plan changed before review finished.")
            }
            (_, Some(done)) => match &done.result.message {
                Err(reason) => unavailable(format!(
                    "No critique was saved ({reason}). The attempt may still incur charges."
                )),
                Ok(_) => {
                    unavailable("The reviewer replied, but the critique did not pass validation.")
                }
            },
        }
    }

    // A saved plan precedes the owner's decision about a conditional call.
    fn before_review(&self, n: usize) -> (Phase, String) {
        match (n == self.number(), self.skipped, self.awaiting_intent) {
            (true, Some(reason), _) => unavailable(format!(
                "The reviewer did not start ({}).",
                reason.describe()
            )),
            (true, None, true) => (Phase::PlanSaved, "Waiting for a review record.".into()),
            _ => unavailable("No review attempt is recorded."),
        }
    }
}

fn unconfirmed(id: &str) -> (Phase, String) {
    let valid = id
        .strip_prefix("review-")
        .is_some_and(|suffix| super::super::hex(suffix, 32));
    let request = if valid { id } else { "this request" };

    (
        Phase::Unconfirmed,
        format!(
            "Delivery of {request} is unconfirmed. Charges are possible. Check again locally. Do not resend."
        ),
    )
}

fn unavailable(reason: impl Into<String>) -> (Phase, String) {
    (Phase::ReviewMissing, reason.into())
}
