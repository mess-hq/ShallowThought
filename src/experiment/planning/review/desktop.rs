//! The same replay that qualifies a methodology assessment for the CLI
//! supplies the desktop. A missing or late critique never hides the method.

use std::path::Path;

use super::{
    Mark, Position, Proposal, Review,
    method::{Assessment, Outcome, Severity},
};
use crate::experiment::planning::desktop::{Phase, Plan, Section};

impl Review {
    pub(in crate::experiment::planning) fn reading(&self, home: &Path) -> (Phase, String, Plan) {
        let mut plan = project(&self.latest().plan, self.number());

        if self.problem.is_some() || matches!(self.position, Position::Unknown(_)) {
            return (
                Phase::ReviewMissing,
                "The current review history could not be verified. Only the verified plan is shown.".into(),
                plan,
            );
        }

        let (phase, mut detail) = if let Some(verified) = self.assessment(self.number()) {
            let assessment = verified.assessment;
            plan.critique = critique(assessment);
            match assessment.outcome {
                Outcome::Supported => (Phase::Supported, "No blocking issues found".into()),
                Outcome::RevisionNeeded => (
                    Phase::ChangesNeeded,
                    "The reviewer found a blocking concern.".into(),
                ),
                Outcome::Clarification => (Phase::Clarification, assessment.question.clone()),
            }
        } else {
            self.missing_review(home)
        };

        if !self.current() {
            detail = format!("Historical proposal. The draft or latest request changed. {detail}");
        } else if self.receipt().is_ok() {
            detail.push_str(" A separate design approval is on record.");
        }

        (phase, detail, plan)
    }

    fn missing_review(&self, home: &Path) -> (Phase, String) {
        let Some(turn) = self.methodology(self.number()) else {
            return self.before_review(home);
        };

        match (turn.mark, &turn.completion) {
            (Some(Mark::Account), _) => {
                unavailable("The lost review was accounted for. Its cost and result remain unknown.")
            }
            (_, None) if self.offline || turn.mark == Some(Mark::Lost) => (
                Phase::Uncertain,
                "Review delivery or cleanup is uncertain. The call may have incurred charges. Do not retry.".into(),
            ),
            (Some(Mark::Cancel), None) => {
                (Phase::Cancelling, "Waiting for the reviewer to stop.".into())
            }
            (_, None) => (
                Phase::Reviewing,
                "The planner has finished. Waiting for a fresh review of the method.".into(),
            ),
            (Some(Mark::Cancel), _) => unavailable("The review was cancelled."),
            (_, Some(done)) if turn.expired(done) => {
                unavailable("The review missed the shared deadline.")
            }
            (_, Some(done)) if done.superseded => {
                unavailable("The plan changed before review finished.")
            }
            (_, Some(done)) => {
                let reason = match &done.result.message {
                    Err(reason) => format!("The review failed. {reason}."),
                    Ok(_) => "The critique did not pass the review checks.".into(),
                };

                unavailable(reason)
            }
        }
    }

    // Saving the plan and admitting its conditional review are separate
    // commits. Never imply a call in the gap between them.
    fn before_review(&self, home: &Path) -> (Phase, String) {
        if let Some(reason) = self.skipped {
            return unavailable(reason.describe());
        }

        if self.current()
            && self
                .permit
                .as_ref()
                .is_some_and(|p| p.awaiting_intent(home))
        {
            return (Phase::PlanSaved, "Waiting for a review record.".into());
        }

        unavailable("No review has been recorded.")
    }
}

fn unavailable(reason: impl Into<String>) -> (Phase, String) {
    (Phase::ReviewMissing, reason.into())
}

fn project(p: &Proposal, revision: usize) -> Plan {
    let method = vec![
        Section::new("First test", &p.first_test),
        Section::new("Decision rule", &p.stop),
        Section::new("Suggested thresholds", &p.suggested_thresholds),
    ];
    let mut details = vec![
        Section::new("Decision", &p.decision),
        Section::new("Why this test", &p.rationale),
        Section::new("Constraints", &p.constraints),
        Section::new("Planner’s summary of your question", &p.user_statements),
    ];

    for (index, test) in p.comparisons.iter().enumerate() {
        details.extend([
            Section::new(format!("Comparison {}", index + 1), &test.0.vary),
            Section::new("Hold fixed", &test.0.hold_fixed),
            Section::new("Measure", &test.0.measure),
            Section::new("Check correctness", &test.0.correctness),
        ]);

        for (hypothesis, prediction) in p.hypotheses.iter().zip(&test.0.predictions) {
            details.push(Section::new("Hypothesis", hypothesis));
            details.push(Section::new("Prediction", prediction));
        }
    }

    details.extend([
        Section::new("Still unknown", &p.unknowns),
        Section::new("Assumptions", &p.assumptions),
        Section::new("Reusable evidence", &p.reuse),
        Section::new("Evaluation needed", &p.evaluator_work),
        Section::new("Estimated resources", &p.resources),
        Section::new("Permissions needed", &p.permissions),
    ]);
    Plan {
        revision,
        method,
        critique: Vec::new(),
        details,
    }
}

fn critique(a: &Assessment) -> Vec<Section> {
    let mut sections = Vec::new();

    for finding in &a.findings {
        let f = &finding.0;

        let kind = match f.severity {
            Severity::Blocker => "Blocker",
            Severity::MissingDecision => "Missing decision",
            Severity::Limitation => "Limitation",
        };

        sections.push(Section::new(
            format!("{kind} · {}", f.target),
            &f.consequence,
        ));

        if !f.constraint.is_empty() {
            sections.push(Section::new("Researcher’s constraint", &f.constraint));
        }

        sections.push(Section::new("Smallest repair", &f.repair));
    }

    sections.extend([
        Section::new("What this can tell you", &a.conclusion),
        Section::new("Limits", &a.limits),
        Section::new("Competing explanation", &a.alternative),
        Section::new("What would change the decision", &a.decision_test),
    ]);
    sections
}
