//! Trusted labels stay outside indented worker and researcher text.

mod diff;
mod discussion;
mod method;

use super::{
    super::render::{field, proposal, quote, short, source},
    Error, Position, Preview, Review, Role,
    decision::{Action, Confirmation, Unavailable},
};
use crate::experiment::escape::{diagnostic, displayed};

const AUTHORITY: &str = "This grants no authority to generate code, run tests, adopt a result or use tho run --approve-plan.";

impl Review {
    pub fn summary(&self) -> String {
        let p = &self.latest().plan;
        let mut lines = vec![self.heading()];
        lines.extend(self.insight(self.number()));

        if self
            .assessment(self.number())
            .is_none_or(|a| a.assessment.primary().is_none())
        {
            lines.push(short("Decision", &p.decision));
        }

        lines.extend([
            short("First test", &p.first_test),
            short("Cost estimate", &p.resources),
            short("Before running", &p.permissions),
        ]);

        if let Some(reason) = &self.problem {
            lines.push(diagnostic(reason, 512));
        }

        if let Position::Unknown(reason) = &self.position {
            lines.push(diagnostic(reason, 512));
        }

        if let Some(turn) = self.turns.last()
            && turn.intent.inputs.role != Role::Methodology
        {
            lines.push(turn.status(self.offline));
        }

        lines.join("\n")
    }

    // Historical approvals keep the rule for their own plan even after
    // a withdrawal and a change to a different experiment.
    pub(super) fn approval_requirement(&self, revision: usize, requested: bool) -> &'static str {
        let Some(plan) = self
            .revision(revision)
            .and_then(|r| super::hash(&r.plan).ok())
        else {
            return "Cannot verify the evaluator review requirement for this plan.";
        };
        requirement(requested, Some(&plan))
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
                Frozen review preference {} · additional review requested {}\n{}",
                receipt.decision.id,
                receipt.decision.decided_ms,
                receipt.decision_sha256,
                receipt.source.record_sha256,
                receipt.source.review_required,
                receipt.review_flag,
                self.approval_requirement(
                    receipt.decision.revision,
                    receipt.evaluator_review_required
                ),
            ));
            lines.push(short(
                "Approved constraints",
                &receipt.revision.plan.constraints,
            ));
            lines.push(format!(
                "{} · assessment SHA-256 {}",
                receipt.assessment.review, receipt.assessment.sha256
            ));
            lines.push(self.boundary());
        } else if let Ok((decision, link)) = self.receipt() {
            lines.push(format!("Legacy approval {} · decision SHA-256 {}\nNo methodology review. Withdraw, request review and approve again before handoff.", decision.id, link.sha256));
        }

        lines.extend(self.latest_exchange(approved.is_ok()));
        lines.extend(self.latest_round());
        lines.extend(self.latest_preparation());
        lines.join("\n")
    }

    // An approval settles the design, whether or not a draft exists.
    fn boundary(&self) -> String {
        if let Some(summary) = &self.preparations.experiment_summary {
            return format!("Design approval only. {summary}\n{AUTHORITY}");
        }

        let evaluator = if self.has_qualification_history() {
            "Check results and unsettled work are in the checks view."
        } else if self.has_draft() {
            "An evaluator draft exists as text. Its behavior is unchecked."
        } else {
            "No evaluator has been created."
        };

        format!("Design only. {evaluator} No experiment has run.\n{AUTHORITY}")
    }

    // The receipt stays visible after approval. Past corrections and their
    // local diffs remain available via history and diff.
    fn latest_exchange(&self, approved: bool) -> Option<String> {
        let index = self
            .turns
            .iter()
            .rposition(|t| t.intent.inputs.role != Role::Methodology)?;
        let turn = &self.turns[index];

        if approved && turn.intent.inputs.role == Role::Change {
            return None;
        }

        let revised = turn
            .completion
            .as_ref()
            .is_some_and(|c| c.revision_sha256.is_some());

        // A complete diff may fill many screens. Keep the new critique in
        // view and the comparison one command away.
        Some(if revised {
            format!(
                "Local diff · v{} → v{} · See the diff view for every change.",
                turn.revision,
                self.number()
            )
        } else {
            self.exchange(index)
        })
    }

    pub fn show_plan(&self, number: Option<usize>) -> String {
        let n = number.unwrap_or(self.number());
        let Some(revision) = self.revision(n) else {
            return "No such plan revision. See the review view for saved revisions.".into();
        };
        let s = &self.source;

        let heading = if n == self.number() {
            self.heading()
        } else {
            format!("Plan v{n} · historical revision")
        };

        let mut lines = vec![heading];
        lines.extend(self.insight(n));
        lines.extend([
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
        ]);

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
        lines.push(
            "Suggested thresholds are advisory. The sources view lists the retained lines.".into(),
        );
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

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "A confirmation discloses the exact decision before commitment"
        )
    )]
    pub fn decision_prompt(&self, confirmation: &Confirmation) -> String {
        let n = self.number();

        match &confirmation.action {
            Action::Approve {
                evaluator_review_required,
                review_flag,
                ..
            } => format!(
                "{}\n{}\n{}\nFrozen review preference {} · additional review requested {}\n{}\n\
                Approve plan v{n} as written? Approval spends nothing.",
                self.method(None),
                self.show_plan(None),
                self.approval_requirement(n, *evaluator_review_required),
                self.source.review_required,
                review_flag,
                self.boundary()
            ),
            Action::Withdraw {
                approval,
                approval_sha256,
            } => {
                let mut lines = vec![format!(
                    "Withdraw approval of plan v{n} · plan SHA-256 {}\n\
                    {approval} · decision SHA-256 {approval_sha256}\n\
                    Keep this receipt as history. Handoff will require fresh approval, even if a correction fails.",
                    self.latest().sha256
                )];
                lines.extend(self.retired_work(approval));
                lines.join("\n")
            }
        }
    }

    fn heading(&self) -> String {
        let label = match self.handoff() {
            Ok(_) => "approved".into(),
            Err(Unavailable::Unapproved) if self.eligible().is_some() => {
                "Methodology reviewed · Ready for your decision".into()
            }
            Err(Unavailable::Unapproved) => self
                .assessment(self.number())
                .map_or("awaiting review", |a| a.assessment.label())
                .into(),
            Err(Unavailable::Unverified(_)) => "review history could not be verified".into(),
            Err(Unavailable::Unknown(_)) => "latest proposal unknown".into(),
            Err(reason) => reason.to_string(),
        };

        format!("Plan v{} · {label}", self.number())
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    pub fn summary(&self) -> String {
        let i = &self.inputs;

        let (role, calls) = match i.role {
            Role::Ask => ("one question about", "one read-only call"),
            Role::Change => ("one correction to", "up to 2 read-only calls"),
            Role::Methodology => ("methodology review of", "one read-only call"),
        };

        let mut disclosure =
            "Shares the frozen brief, plan, selected excerpts and applicable corrections."
                .to_owned();

        if let Some(discussion) = &self.request.discussion {
            disclosure.push_str("\nShares this message and any unanswered requests.");

            if let Some(e) = &discussion.previous {
                disclosure.push_str(&format!(
                    " Includes exchange {} · {:?} about v{}.",
                    e.number, e.role, e.revision
                ));
            }

            if discussion.methodology.is_some() {
                disclosure
                    .push_str("\nThe planner also receives the current methodology critique.");
            }

            disclosure.push_str(&format!("\n{}", field("Researcher message", &i.message)));
        }

        if i.role == Role::Change {
            disclosure.push_str("\nOnly if the plan changes, a fresh process reviews the replacement, frozen brief, selected excerpts and applicable corrections. Both calls share the deadline.");
        }

        if i.role == Role::Methodology {
            disclosure
                .push_str("\nA fresh process reviews this exact revision without regenerating it.");
        }

        format!(
            "{}\n{role} v{} · {calls} · {} seconds maximum in total\n\
            {} · plan SHA-256 {}\n\
            {disclosure}\n\
            Usage may be billed. Cost unknown. No tools authorized. CLI isolation is not guaranteed.",
            i.settings.disclosure(i.role.need(), &self.costs),
            self.stamp.revision,
            i.settings.seconds,
            i.role.grant(),
            self.stamp.plan_sha256,
        )
    }

    pub fn inspect(&self) -> Result<String, Error> {
        let request = serde_json::to_string(&self.request)?;
        Ok(format!(
            "Exact {} stdin · SHA-256 {}\n{}\nResponse schema · SHA-256 {}\n{}",
            self.inputs
                .settings
                .runtime
                .live()
                .map_or("provider", |live| live.provider.info().label),
            self.inputs.stdin_sha256,
            quote(&request),
            self.inputs.schema_sha256,
            quote(self.inputs.role.schema())
        ))
    }
}

pub(super) fn requirement(requested: bool, plan: Option<&str>) -> &'static str {
    if requested {
        "Evaluator review requested and required before any later execution."
    } else if crate::experiment::reviewed_controls::requires_review(requested, plan) {
        "This plan requires evaluator review before use. Evaluator work still needs separate authority."
    } else {
        "Evaluator review was not requested. Evaluator work still needs separate authority."
    }
}
