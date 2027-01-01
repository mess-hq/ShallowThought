//! Lead with the decision at risk. Keep the complete assessment and its
//! verified references available without a provider or working tree.

use super::{Review, Role, Unavailable, field, short};
use crate::experiment::planning::review::method::{Assessment, Finding, Outcome, Severity};

impl Review {
    pub fn method(&self, number: Option<usize>) -> String {
        let n = number.unwrap_or(self.number());
        let Some(revision) = self.revision(n) else {
            return "No such plan revision. See the review view for saved revisions.".into();
        };
        let mut lines = vec![
            format!("Methodology review · plan v{n} · {}", self.id()),
            format!("Plan SHA-256 {}", revision.sha256),
        ];

        if let Some(verified) = self.assessment(n) {
            lines.push(format!(
                "{} · assessment SHA-256 {}",
                verified.id.review, verified.id.sha256
            ));
            lines.extend(verified.assessment.details());
            lines.push(
                "Check the reasoning yourself. A fresh context can share the planner's biases. \
                 Matching quotes locate source text. Check whether it supports the inference."
                    .into(),
            );
        } else {
            lines.push(self.missing(n));
        }

        lines.join("\n")
    }

    pub(super) fn insight(&self, n: usize) -> Vec<String> {
        let Some(verified) = self.assessment(n) else {
            return vec![self.missing(n)];
        };
        let a = verified.assessment;
        let mut lines = Vec::new();

        if n != self.number() || !matches!(self.receipt(), Err(Unavailable::Unapproved)) {
            lines.push(a.label().into());
        }

        if let Some(f) = a.primary() {
            if a.outcome == Outcome::Clarification {
                lines.push(field("Researcher decision needed", &a.question));
            } else {
                lines.push(short("Claim at risk", &a.decision));
            }

            lines.push(short("Why", &f.consequence));
            lines.push(short("Smallest change", &f.repair));
        }

        lines.push(short("Can establish", &a.conclusion));
        lines.push(short("Still unknown", &a.limits));

        if a.outcome == Outcome::Clarification {
            lines.push("The design needs clarification. Different objectives or sources require a new proposal.".into());
        }

        for finding in &a.findings {
            if finding.0.severity == Severity::Limitation {
                lines.push(short("Limitation", &finding.0.consequence));
            }
        }

        lines
    }

    fn missing(&self, n: usize) -> String {
        let mut result = if let Some(turn) = self.methodology(n) {
            turn.status(self.offline)
        } else if n == self.number()
            && let Some(reason) = self.skipped
        {
            format!("Methodology review incomplete · {}", reason.describe())
        } else if n == self.number() && self.approved() {
            "Legacy approval without a critique. Withdraw before requesting review.".into()
        } else {
            "Methodology review incomplete · no assessment saved. The plan is provisional.".into()
        };

        if n == self.number() && self.check_turn(Role::Methodology).is_ok() {
            result.push_str("\nA new review of this plan requires separate consent. Nothing is retried automatically.");
        }

        result
    }
}

impl Assessment {
    pub(super) fn label(&self) -> &'static str {
        match self.outcome {
            Outcome::Supported => "Methodology reviewed · Supports this decision",
            Outcome::RevisionNeeded => "Methodology review · Revision needed",
            Outcome::Clarification => "Methodology review · Clarification needed",
        }
    }

    fn details(&self) -> Vec<String> {
        let mut lines = vec![
            self.label().into(),
            field("Decision reviewed", &self.decision),
            field("Can establish", &self.conclusion),
            field("Still unknown", &self.limits),
            field(
                "Competing explanation or distinguishing evidence",
                &self.alternative,
            ),
            field("What would change the decision", &self.decision_test),
        ];

        if self.outcome == Outcome::Clarification {
            lines.push(field("Researcher decision needed", &self.question));
        }

        for f in &self.findings {
            f.0.show(&mut lines);
        }

        lines
    }
}

impl Finding {
    fn show(&self, lines: &mut Vec<String>) {
        let label = match self.severity {
            Severity::Blocker => "Blocker",
            Severity::MissingDecision => "Missing decision",
            Severity::Limitation => "Limitation",
        };

        lines.push(format!("{label} · {}", self.target));

        if !self.constraint.is_empty() {
            lines.push(field(
                "Researcher constraint · checked quote",
                &self.constraint,
            ));
        }

        lines.push(field("Consequence", &self.consequence));
        lines.push(field("Smallest change", &self.repair));

        for citation in &self.citations {
            let o = &citation.0;
            lines.push(field(
                &format!(
                    "Reviewer claim · {} lines {}–{}",
                    o.source_id, o.first, o.last
                ),
                &o.claim,
            ));
            lines.push(field("Checked quote", &o.quote));
        }
    }
}
