//! Show provenance even for failed and interrupted calls. An invalid reply
//! stays private and never becomes terminal instructions or model context.

use std::path::Path;

use rusqlite::Connection;

use super::{Review, diagnostic, field};
use crate::experiment::{
    planning::review::{
        Mark, Preparations, Role, Rounds, Turn,
        contract::{Reply, Validation},
        decision::Action,
    },
    service,
    worker::Usage,
};

impl Review {
    // Both journals can verify attempts independently of a missing plan.
    // Damage in one must neither hide the other nor imply an approval.
    pub fn calls_without_plan(
        db: &Connection,
        home: &Path,
        draft: &str,
        proposal: Option<&str>,
    ) -> Vec<String> {
        let Ok(offline) = service::owner_absent(home) else {
            return vec!["Cannot verify owner status. Preserve the private home.".into()];
        };
        let mut calls =
            Rounds::calls_without_plan(db, draft, proposal, offline).unwrap_or_default();
        calls.extend(
            Preparations::calls_without_plan(db, draft, proposal, offline).unwrap_or_default(),
        );

        if !calls.is_empty() {
            calls.insert(
                0,
                "Call accounting only. These attempts cannot verify a plan or approval. \
                 Check each outstanding process, disclosure and possible charges independently. \
                 See tho account --help."
                    .into(),
            );
        }

        calls
    }

    pub fn history(&self) -> String {
        let mut lines = vec![self.heading()];

        for (i, revision) in std::iter::once(&self.original)
            .chain(&self.changes)
            .enumerate()
        {
            lines.push(format!("Plan v{} · SHA-256 {}", i + 1, revision.sha256));
        }

        for (decision, link) in &self.decisions {
            let action = match &decision.action {
                Action::Approve {
                    evaluator_review_required,
                    review_flag,
                    assessment,
                } => format!(
                    "approved · additional review requested {review_flag} · {} · {}",
                    self.approval_requirement(decision.revision, *evaluator_review_required),
                    assessment.as_ref().map_or_else(
                        || "legacy approval without methodology review".into(),
                        |a| format!("{} · assessment SHA-256 {}", a.review, a.sha256)
                    )
                ),
                Action::Withdraw { approval, .. } => format!("withdrew {approval}"),
            };

            lines.push(format!(
                "Decision history · v{} · {action} · {} Unix ms\n{} · SHA-256 {}",
                decision.revision, decision.decided_ms, decision.id, link.sha256,
            ));
        }

        for (i, turn) in self.turns.iter().enumerate() {
            let input = &turn.intent.inputs;
            lines.push(format!(
                "{} · {} · {} · {} seconds · deadline {} Unix ms\n\
                 Owner {} · build {} · stdin SHA-256 {}\n{}",
                turn.id(),
                turn.intent.grant.name,
                input.settings.assignments(input.role.need()),
                input.settings.seconds,
                turn.intent.deadline_ms,
                diagnostic(&turn.intent.owner, 128),
                diagnostic(&turn.intent.build, 128),
                input.stdin_sha256,
                turn.status(self.offline)
            ));

            if let Some(done) = &turn.completion {
                let r = &done.result;
                lines.push(format!(
                    "  {} · {} ms · observed model {} · {} · billed cost unknown",
                    r.status,
                    r.elapsed_ms,
                    diagnostic(
                        r.observation.observed_model.as_deref().unwrap_or("unknown"),
                        128
                    ),
                    Usage::describe(r.observation.usage)
                ));

                r.provider_details(&mut lines);

                if let Err(reason) = r.message {
                    lines.push(format!("  {reason}"));
                }
            } else {
                lines.push("  Settlement, usage and cost unknown.".into());
            }

            if input.role == Role::Methodology {
                if turn.reply.is_some() {
                    lines.push(self.method(Some(turn.revision)));
                }
            } else {
                lines.push(self.exchange(i));
            }
        }

        lines.extend(self.round_history());
        lines.extend(self.preparation_history());
        lines.join("\n")
    }

    pub(super) fn exchange(&self, index: usize) -> String {
        let t = &self.turns[index];
        let mut lines = vec![field(
            &format!(
                "Exchange {} · researcher {:?} on v{}",
                index + 1,
                t.intent.inputs.role,
                t.revision
            ),
            &t.intent.inputs.message,
        )];

        match &t.reply {
            Some(Reply::Answer {
                explanation,
                citations,
            }) => {
                lines.push(field("Agent answer", explanation));

                for citation in citations {
                    let o = &citation.0;
                    lines.push(field(
                        &format!("Agent claim · {} lines {}–{}", o.source_id, o.first, o.last),
                        &o.claim,
                    ));
                    lines.push(field("Checked quote", &o.quote));
                }

                lines.push("Matching text alone cannot prove the claim.".into());
            }
            Some(Reply::Unknown { reason }) => lines.push(field("Agent answer · unknown", reason)),
            Some(Reply::Revision { summary, .. }) => lines.push(field("Agent summary", summary)),
            Some(Reply::Unchanged { reason }) => lines.push(field("Agent explanation", reason)),
            Some(Reply::Clarification { question, why }) => {
                lines.push(field("Agent clarification", question));
                lines.push(field("Why", why));
                lines.push("The design needs clarification. A new objective or sources require a fresh proposal.".into());
            }
            Some(Reply::Assessment(_)) | None => {}
        }

        if t.reply.is_some()
            && t.completion
                .as_ref()
                .is_some_and(|d| d.revision_sha256.is_none())
        {
            lines.push(format!("Plan v{} is unchanged.", t.revision));
        }

        lines.join("\n")
    }
}

impl Turn {
    pub(in crate::experiment::planning::review) fn status(&self, offline: bool) -> String {
        let action = match self.intent.inputs.role {
            Role::Ask => "Question",
            Role::Change => "Correction",
            Role::Methodology => "Methodology review",
        };

        let state = match (self.mark, &self.completion) {
            (Some(Mark::Account), _) => {
                "unsettled call accounted for. Its cost and result remain unknown."
            }
            (_, None) if offline || self.mark == Some(Mark::Lost) => {
                "owner lost or cleanup uncertain. Account for the process and cost. Do not retry."
            }
            (Some(Mark::Cancel), None) => "cancelling. Reload to check settlement.",
            (Some(Mark::Cancel), Some(_)) => "cancelled",
            (_, Some(done)) if self.expired(done) => "deadline expired",
            (_, Some(done)) if done.superseded => {
                "superseded while pending. Result retained as history only."
            }
            (_, Some(done)) => validation(&done.result.validation),
            (_, None) => "pending. You may leave and reopen this draft.",
        };

        format!("{action} about v{} · {state}", self.revision)
    }
}

fn validation(v: &Validation) -> &'static str {
    match v {
        Validation::Answer => "answer saved",
        Validation::Unknown => "unknown",
        Validation::Clarification => "clarification requested",
        Validation::Unchanged => "no change",
        Validation::Revision => "revision saved",
        Validation::Assessment(_) => "assessment saved",
        Validation::InvalidReply => "invalid reply or citation",
        Validation::Oversized => "reply too large",
        Validation::Failed => "provider attempt failed",
    }
}
