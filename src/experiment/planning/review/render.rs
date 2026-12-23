//! Trusted labels stay outside indented worker and researcher text.

mod diff;
mod discussion;

use super::{
    super::render::{field, proposal, quote, short, source},
    Error, Position, Preview, Review, Role,
    decision::{Action, Confirmation, Unavailable},
};
use crate::experiment::escape::{diagnostic, displayed};

const BOUNDARY: &str = "Design only. No evaluator has been created. No experiment has run.\n\
This grants no authority to generate code, run tests, adopt a result or use tho run --approve-plan.";

impl Review {
    pub fn summary(&self) -> String {
        let p = &self.latest().plan;
        let mut lines = vec![
            self.heading(),
            short("Decision", &p.decision),
            short("First test", &p.first_test),
            short("Why", &p.rationale),
            short("Tradeoff / stop", &p.stop),
            short("Unknown", &p.unknowns),
            short("Cost estimate", &p.resources),
            short("Open permissions", &p.permissions),
        ];

        if let Some(reason) = &self.problem {
            lines.push(diagnostic(reason, 512));
        }

        if let Position::Unknown(reason) = &self.position {
            lines.push(diagnostic(reason, 512));
        }

        if let Some(turn) = self.turns.last() {
            lines.push(turn.status(self.offline));
        }

        lines.join("\n")
    }

    pub fn open_plan(&self) -> String {
        let mut lines = vec![
            format!(
                "Proposal {} · Draft revision {}",
                self.source.number, self.source.draft_revision
            ),
            self.summary(),
            format!("{} · {}", self.id(), self.draft()),
            format!("Plan SHA-256 {}", self.latest().sha256),
        ];

        let approved = self.handoff();

        if let Ok(receipt) = &approved {
            lines.push(format!(
                "Local human decision {} at {} Unix ms · SHA-256 {}\nSource record SHA-256 {}\n\
                Frozen review preference {} · --review used {}\n{}",
                receipt.decision.id,
                receipt.decision.decided_ms,
                receipt.decision_sha256,
                receipt.source.record_sha256,
                receipt.source.review_required,
                receipt.review_flag,
                requirement(receipt.evaluator_review_required),
            ));
            lines.push(short(
                "Approved constraints",
                &receipt.revision.plan.constraints,
            ));
            lines.push(BOUNDARY.into());
        }

        if let Some(index) = self.turns.len().checked_sub(1) {
            // The receipt stays visible after approval. Past corrections
            // and their local diffs remain available via history and diff.
            if approved.is_ok() && self.turns[index].intent.inputs.role == Role::Change {
                return lines.join("\n");
            }

            lines.push(self.exchange(index));

            if self.turns[index]
                .completion
                .as_ref()
                .is_some_and(|c| c.revision_sha256.is_some())
            {
                lines.push(self.diff(None));
            }
        }

        lines.join("\n")
    }

    pub fn show_plan(&self, number: Option<usize>) -> String {
        let n = number.unwrap_or(self.number());
        let Some(revision) = self.revision(n) else {
            return "No such plan revision. Use history to see saved revisions.".into();
        };
        let s = &self.source;

        let heading = if n == self.number() {
            self.heading()
        } else {
            format!("Plan v{n} · historical revision")
        };

        let mut lines = vec![
            heading,
            format!("Plan SHA-256 {}", revision.sha256),
            format!("{} · record SHA-256 {}", s.proposal, s.record_sha256),
            format!(
                "{} · revision {} · brief SHA-256 {}",
                s.draft, s.draft_revision, s.brief_sha256
            ),
            format!(
                "Inventory SHA-256 {}\nSelected excerpts SHA-256 {}",
                s.inventory_sha256, s.selected_sha256
            ),
            field("Frozen research brief", &self.brief),
        ];

        if let Some(parent) = self.revision(n - 1) {
            lines.push(format!("Parent v{} · SHA-256 {}", n - 1, parent.sha256));
        }

        for correction in &revision.corrections {
            lines.push(field("Researcher correction · verbatim", correction));
        }

        if n == self.number() && !self.clarifications.is_empty() {
            lines.push(
                "Unapplied corrections still need clarification. Approval excludes these requests."
                    .into(),
            );

            for message in &self.clarifications {
                lines.push(field("Researcher request · unapplied", message));
            }
        }

        for excerpt in &self.selected {
            let source = &excerpt.source;
            lines.push(format!(
                "Archived source · {} · {} · lines {}–{}",
                source.id,
                displayed(&source.path),
                source.first,
                source.last
            ));
        }

        lines.push(
            "Agent proposal · quotes locate source text. Assess each inference independently."
                .into(),
        );
        proposal(&revision.plan, &mut lines);
        lines
            .push("Suggested thresholds are advisory. Type sources for the retained lines.".into());
        lines.join("\n")
    }

    pub fn sources(&self) -> String {
        let mut lines = vec![format!(
            "{} · {} frozen excerpts · inventory SHA-256 {}",
            self.id(),
            self.selected.len(),
            self.source.inventory_sha256
        )];
        lines.extend(self.selected.iter().map(source));
        lines.join("\n")
    }

    pub fn decision_prompt(&self, confirmation: &Confirmation) -> String {
        let n = self.number();

        match &confirmation.action {
            Action::Approve {
                evaluator_review_required,
                review_flag,
            } => format!(
                "{}\n{}\nFrozen review preference {} · --review used {}\n{}\n\
                Approve plan v{n} as written? Approval spends nothing.",
                self.show_plan(None),
                requirement(*evaluator_review_required),
                self.source.review_required,
                review_flag,
                BOUNDARY
            ),
            Action::Withdraw {
                approval,
                approval_sha256,
            } => format!(
                "Withdraw approval of plan v{n} · plan SHA-256 {}\n\
                {approval} · decision SHA-256 {approval_sha256}\n\
                Keep this receipt as history. Handoff will require fresh approval, even if a correction fails.",
                self.latest().sha256
            ),
        }
    }

    /// Names the approval that a draft edit or a newer request would
    /// retire. Unapproved review work becomes historical as well, like any
    /// proposal after an edit, and needs no warning of its own.
    pub fn standing(&self) -> Option<String> {
        let approved = self.handoff().ok()?;
        Some(format!(
            "approval {} of plan v{} · plan SHA-256 {}",
            approved.decision.id,
            self.number(),
            approved.revision.sha256
        ))
    }

    fn heading(&self) -> String {
        let label = match self.handoff() {
            Ok(_) => "approved".into(),
            Err(Unavailable::Unapproved) => "awaiting review".into(),
            Err(Unavailable::Unverified(_)) => "review history could not be verified".into(),
            Err(Unavailable::Unknown(_)) => "latest proposal unknown".into(),
            Err(reason) => reason.to_string(),
        };

        format!("Plan v{} · {label}", self.number())
    }
}

impl Preview {
    pub fn summary(&self) -> String {
        let i = &self.inputs;

        let role = match i.role {
            Role::Ask => "one question about",
            Role::Change => "one correction to",
        };

        let previous = self.request.previous.as_ref().map_or_else(
            || "No prior exchange included.".to_string(),
            |e| {
                format!(
                    "Includes exchange {} · {:?} about v{} · inspect for the exact text.",
                    e.number, e.role, e.revision
                )
            },
        );
        format!(
            "Codex · {} · {role} v{} · one read-only call · {} seconds maximum\n\
            {} · plan SHA-256 {}\n\
            Shares the frozen brief, current plan, selected excerpts, applicable corrections and this message.\n\
            {previous}\n{}\n\
            Usage may be billed. Cost unknown. No tools authorized. CLI isolation is not guaranteed.\n\
            [I] Inspect exact inputs   [Enter] Cancel",
            diagnostic(i.model(), 128),
            self.stamp.revision,
            i.settings.seconds,
            i.role.grant(),
            self.stamp.plan_sha256,
            field("Researcher message", &i.message),
        )
    }

    pub fn inspect(&self) -> Result<String, Error> {
        let request = serde_json::to_string(&self.request)?;
        Ok(format!(
            "Exact Codex stdin · SHA-256 {}\n{}\nResponse schema · SHA-256 {}\n{}",
            self.inputs.stdin_sha256,
            quote(&request),
            self.inputs.schema_sha256,
            quote(self.inputs.role.schema())
        ))
    }
}

fn requirement(required: bool) -> &'static str {
    if required {
        "Evaluator review requested and required before any later execution."
    } else {
        "Evaluator review was not requested. Evaluator work still needs separate authority."
    }
}
