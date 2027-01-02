//! Keep the proposal in the planner's words. Each concern includes its
//! precise target and the text under review, even when details are folded.

use serde_json::Value;

use super::super::{
    Proposal, Revision,
    decision::Action,
    method::{Outcome, Severity, Verified},
};
use super::{Actions, Error, Plan, Review, Section, invalid};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Supported,
    Blocked,
    MissingDecision,
}

#[derive(Debug)]
pub struct Assessment {
    pub id: String,
    pub sha256: String,
    pub verdict: Verdict,
    pub conclusion: String,
    pub limits: String,
    pub concerns: Vec<Concern>,
}

#[derive(Debug)]
pub struct Concern {
    pub target: String,
    pub proposal: String,
    pub severity: &'static str,
    pub consequence: String,
    pub repair: String,
    pub constraint: String,
}

impl Review {
    pub(super) fn document(&self, n: usize, revision: &Revision) -> Result<Plan, Error> {
        let p = &revision.plan;
        let verified = self.assessment(n);
        let critique = verified.as_ref().map(critique).unwrap_or_default();
        let assessment = verified.map(|a| assessment(a, p)).transpose()?;
        let accepted = self
            .handoff()
            .ok()
            .filter(|a| a.decision.revision == n)
            .map(|a| a.decision.id.clone());
        // Retain a prior, stricter review request for the same design.
        let additional = self.decisions.iter().any(|(d, _)| {
            d.revision == n
                && matches!(
                    d.action,
                    Action::Approve {
                        review_flag: true,
                        ..
                    }
                )
        });

        let actions = if n == self.number() {
            self.actions(additional)
        } else {
            Actions::held("Earlier revision. Return to the latest plan.")
        };

        Ok(Plan {
            revision: n,
            latest: self.number(),
            sha256: revision.sha256.clone(),
            source_sha256: self.source.record_sha256.clone(),
            method: vec![
                Section::new("First test", &p.first_test),
                Section::new("Decision rule", &p.stop),
                Section::new("Suggested thresholds", &p.suggested_thresholds),
            ],
            measurements: p
                .comparisons
                .iter()
                .enumerate()
                .map(|(i, test)| {
                    Section::new(format!("Comparison {} · Measure", i + 1), &test.0.measure)
                })
                .collect(),
            details: details(p),
            assessment,
            critique,
            change: self.change(n),
            reply: self.reply(n),
            decisions: self.receipts(n),
            calls: self.calls(n),
            prior_review_may_cost: self.prior_review_may_cost(n),
            accepted,
            evaluator_review: self
                .approval_requirement(n, self.source.review_required || additional),
            experiment_history: self.preparations.experiment_summary.is_some(),
            actions,
        })
    }
}

fn details(p: &Proposal) -> Vec<Section> {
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
    details
}

fn assessment(verified: Verified<'_>, p: &Proposal) -> Result<Assessment, Error> {
    let a = verified.assessment;
    let plan = serde_json::to_value(p)?;
    let mut concerns = Vec::new();

    for finding in &a.findings {
        let f = &finding.0;

        let severity = match f.severity {
            Severity::Blocker => "Blocker",
            Severity::MissingDecision => "Missing decision",
            Severity::Limitation => "Limitation",
        };

        concerns.push(Concern {
            severity,
            target: f.target.clone(),
            proposal: super::super::method::at_target(&plan, "plan", &f.target)
                .map(|value| match value {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .ok_or_else(|| invalid("missing finding target"))?,
            consequence: f.consequence.clone(),
            repair: f.repair.clone(),
            constraint: f.constraint.clone(),
        });
    }

    Ok(Assessment {
        id: verified.id.review,
        sha256: verified.id.sha256,
        verdict: match a.outcome {
            Outcome::Supported => Verdict::Supported,
            Outcome::RevisionNeeded => Verdict::Blocked,
            Outcome::Clarification => Verdict::MissingDecision,
        },
        conclusion: a.conclusion.clone(),
        limits: a.limits.clone(),
        concerns,
    })
}

fn critique(verified: &Verified<'_>) -> Vec<Section> {
    let a = verified.assessment;
    let mut sections = vec![
        Section::new("Decision reviewed", &a.decision),
        Section::new("Competing explanation", &a.alternative),
        Section::new("What would change the decision", &a.decision_test),
    ];

    if !a.question.is_empty() {
        sections.push(Section::new("Reviewer’s question", &a.question));
    }

    sections
}
