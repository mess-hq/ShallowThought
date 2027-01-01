//! Say how an attempt ended, what it may have cost and what to do next.

use rusqlite::Connection;

use super::{
    super::{
        contract::{Reply, Validation},
        journal::Preparations,
        record::Record,
    },
    CURRENT_PLAN, author, interface,
};
use crate::experiment::{
    Error,
    escape::diagnostic,
    planning::{
        record::Stop,
        render::{call_label, field, short},
        review::{Review, attempt::Exposure},
    },
    worker::Usage,
};

impl Preparations {
    pub(in crate::experiment::planning::review) fn calls_without_plan(
        db: &Connection,
        draft: &str,
        proposal: Option<&str>,
        offline: bool,
    ) -> Result<Vec<String>, Error> {
        let mut lines = Vec::new();
        let calls = Self::recover(db, draft, proposal, 0)?;

        for record in calls.iter().filter(|r| r.outstanding()) {
            lines.push(call_label(&record.inputs.id, record.stop, offline));
            lines.extend(record.author_calls(offline));
        }

        Ok(lines)
    }
}

impl Record {
    /// Without a draft, say what is missing and name one next step.
    pub(super) fn shortfall(&self, review: &Review, details: bool) -> Vec<String> {
        let offline = review.offline;
        let mut lines = vec![self.state(offline).to_owned()];

        match self.reply(review) {
            Some(Ok(Reply::Inability { .. })) if !details => lines.push(format!(
                "See evaluator {} for the author's reason and missing fact.",
                self.inputs.number
            )),
            Some(Ok(Reply::Inability { reason, missing })) => lines.extend([
                field("The author's reason", &reason),
                field("Smallest missing fact", &missing),
            ]),
            Some(Err(refusal)) if !details => {
                let reason = match refusal.kind {
                    Validation::UnknownReference => "a reference is outside the approved plan",
                    Validation::MissingReference => "an approved reference has no mapping",
                    Validation::InvalidLines => "a mapping names invalid source lines",
                    _ => &refusal.reason,
                };

                lines.push(format!(
                    "Missing · {reason}. See evaluator {} for details.",
                    self.inputs.number
                ));
            }
            Some(Err(refusal)) => lines.push(format!("Missing · {}", refusal.reason)),
            _ => lines.extend(
                self.message()
                    .and_then(|m| m.as_ref().err())
                    .map(|kind| format!("Missing · {kind}")),
            ),
        }

        lines.push(format!("Next · {}", self.advice(review)));
        lines
    }

    pub(super) fn advice(&self, review: &Review) -> String {
        if self.blocks(review.offline) {
            return if review.offline || self.stop == Some(Stop::Uncertain) {
                "account for the lost call before further work. Nothing is retried.".into()
            } else {
                "the owner continues independently. Read again to check progress.".into()
            };
        }

        // An earlier refusal can share the approval of a later usable draft.
        let Some(latest) = review.preparation(None) else {
            return format!(
                "see preparations {} for this verified record.",
                self.inputs.number
            );
        };

        if latest.inputs.id != self.inputs.id {
            return "see the checks view for the latest preparation.".into();
        }

        if self.basis.loss(review).is_some() {
            return "see the review view for the proposal and its decisions.".into();
        }

        if let Some(parent) = review.failed_correction_parent() {
            return format!(
                "see source {parent} for the parent. An evaluator correction requires fresh consent for a new call."
            );
        }

        if let Err(error) = review.check_prepare() {
            return format!(
                "reload the plan. Preparation unavailable · {}.",
                diagnostic(&error.to_string(), 512)
            );
        }

        let next = if matches!(self.reply(review), Some(Ok(Reply::Inability { .. }))) {
            "adding the missing fact requires withdrawal and a revised plan."
        } else {
            "a new preparation requires fresh consent and may be billed."
        };

        format!("{next}\n{CURRENT_PLAN}")
    }

    /// One line for the next preview.
    pub(in super::super) fn outcome(&self, review: &Review) -> String {
        format!("{} · {}", self.name(), self.state(review.offline))
    }

    fn state(&self, offline: bool) -> &'static str {
        let Some(attempt) = &self.attempt else {
            return if self.held() && !offline {
                "queued"
            } else {
                "stopped before an agent started"
            };
        };

        let Some(done) = &attempt.completion else {
            let unsent = attempt.sent_ms.is_none();
            return match self.stop {
                Some(Stop::Accounted) if unsent => {
                    "accounted for. It was lost during the login check, before any prompt was sent"
                }
                Some(Stop::Accounted) => "accounted for. Its result and cost stay unknown",
                _ if (offline || self.stop == Some(Stop::Uncertain)) && unsent => {
                    "owner lost during the login check. No prompt was sent, but a process may survive"
                }
                _ if offline || self.stop == Some(Stop::Uncertain) => {
                    "owner lost or cleanup uncertain. Its result and cost are unknown"
                }
                Some(_) => "stopping",
                None if unsent => "checking login. No prompt sent yet",
                None => "delivery possible. Waiting for the reply",
            };
        };

        if self.exposure() == Exposure::Unsent {
            return "stopped before the prompt was sent";
        }

        match done.validation {
            Validation::Evaluator | Validation::Inability if attempt.late => {
                "replied after the call was stopped. Not counted"
            }
            Validation::Evaluator => "draft saved",
            Validation::Inability => "the author could not prepare an evaluator",
            Validation::Oversized => "reply refused as too large",
            Validation::Failed => "provider attempt failed",
            _ => "reply refused",
        }
    }

    /// A gap prevents replay against the plan. Restrict this to the facts
    /// the individual call can establish on its own.
    pub(super) fn call_accounting(&self, review: &Review, details: bool) -> String {
        if let Some(terms) = &self.inputs.generated {
            if !details {
                return self.assignments(review, false).join("\n");
            }

            return self.checks_accounting(review, terms).join("\n");
        }

        self.single_call(review.offline, details)
    }

    pub(super) fn single_call(&self, offline: bool, details: bool) -> String {
        let billed = usize::from(self.exposure() == Exposure::Possible);
        let mut summary = format!(
            "{} · {} · Potentially billed {billed} · billed amount unknown",
            self.inputs.id,
            self.state(offline)
        );

        if details && self.outstanding() {
            summary.push_str(&format!(
                "\nAuthor {} · stdin SHA-256 {}\nElapsed time, observed model and usage unknown.",
                author(&self.inputs.settings),
                self.inputs.stdin_sha256
            ));
        }

        summary
    }

    pub(super) fn accounting(&self, review: &Review) -> Vec<String> {
        if let Some(terms) = &self.inputs.generated {
            return self.checks_accounting(review, terms);
        }

        let basis = &self.basis;
        let inputs = &self.inputs;
        let billed = usize::from(self.exposure() == Exposure::Possible);
        let mut lines = vec![
            format!(
                "{} on plan v{} · {} · {} · {}",
                self.name(),
                basis.revision,
                inputs.id,
                self.grant.name,
                self.state(review.offline)
            ),
            review.standing(self),
            format!("Author request v{} · {}", self.version, self.delivery()),
            format!("Plan revision SHA-256 {}", basis.plan_sha256),
            format!("Grant inputs SHA-256 {}", self.grant.inputs_sha256),
            format!("Response schema v1 SHA-256 {}", inputs.schema_sha256),
            format!(
                "{} · SHA-256 {}\n{} · assessment SHA-256 {}",
                basis.decision,
                basis.decision_sha256,
                basis.assessment.review,
                basis.assessment.sha256
            ),
            format!(
                "Author {} · 1 call at most · {} seconds · deadline {} Unix ms\n\
                 Owner {} · build {} · stdin SHA-256 {}",
                author(&inputs.settings),
                inputs.settings.seconds,
                self.deadline_ms,
                diagnostic(&self.owner, 128),
                diagnostic(&self.build, 128),
                inputs.stdin_sha256
            ),
            format!("Potentially billed {billed} · billed amount unknown"),
        ];

        lines.extend(self.recorded_interface());
        lines.extend(review.assignment_history(self));

        if let Some(retired) = &self.retired {
            lines.push(format!(
                "Stopped at {} Unix ms because {}",
                retired.at_ms,
                retired.reason.describe()
            ));
        }

        match self.attempt.as_ref().map(|a| &a.completion) {
            None => {}
            Some(None) => {
                lines.push("  Elapsed time, observed model and usage unknown.".into());
            }
            Some(Some(done)) => {
                let seen = &done.observation;
                lines.push(format!(
                    "  {} · {} ms · observed model {} · {}",
                    done.status,
                    done.elapsed_ms,
                    diagnostic(seen.observed_model.as_deref().unwrap_or("unknown"), 128),
                    Usage::describe(seen.usage)
                ));
                done.provider_details(&mut lines);
                lines.extend(done.message.as_ref().err().map(|e| format!("  {e}")));
            }
        }

        match self.reply(review) {
            Some(Err(refusal)) => lines.push(format!("  {}", refusal.reason)),
            Some(Ok(Reply::Inability { missing, .. })) => {
                lines.push(format!("  {}", short("Smallest missing fact", &missing)));
            }
            _ => {}
        }

        lines.extend(self.draft.as_ref().map(|d| {
            format!(
                "  Source SHA-256 {} · submission v{} SHA-256 {}",
                d.source_sha256, d.version, d.submission_sha256
            )
        }));
        lines
    }

    fn recorded_interface(&self) -> Vec<String> {
        let Some(binding) = &self.inputs.binding else {
            return vec!["Generic v1 · no public contract or guide in this request.".into()];
        };

        vec![
            format!("Recorded interface · {}", interface(binding)),
            format!("Plan content SHA-256 {}", binding.plan_content_sha256),
            format!("Declaration SHA-256 {}", binding.contract_sha256),
            format!("Guide SHA-256 {}", binding.guide_sha256),
        ]
    }
}
