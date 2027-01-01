//! Account for both sessions even when a reply failed or an owner was
//! lost. Only the explicit controls view may quote a control-author reply.

use super::{
    super::{
        contract::{Assignment, Validation},
        generated::{self, Terms},
    },
    Record, Review, Stage, diagnostic,
    disclosure::recipients,
};
use crate::experiment::{
    planning::{
        record::Stop,
        render::field,
        review::attempt::{Attempt, Exposure},
    },
    worker::Usage,
};

#[derive(Clone, Copy)]
enum View<'a> {
    Summary(&'a Review),
    Details(&'a Review),
    Calls { offline: bool },
}

impl View<'_> {
    fn offline(self) -> bool {
        match self {
            Self::Summary(review) | Self::Details(review) => review.offline,
            Self::Calls { offline } => offline,
        }
    }

    fn missing_reply(self, label: &str, sent: &str, stop: Option<Stop>) -> String {
        let state = match stop {
            Some(Stop::Accounted) => "accounted for · result and cost unknown",
            _ if self.offline() || stop == Some(Stop::Uncertain) => {
                "owner lost or cleanup uncertain · do not retry"
            }
            _ => "pending",
        };

        let mut line = format!("{label} · {state} · {sent}");

        if matches!(self, Self::Calls { .. }) {
            line.push_str("\n  Elapsed time, observed model and usage unknown.");
        }

        line
    }
}

impl Record {
    pub(super) fn billed(&self) -> usize {
        self.attempt
            .iter()
            .chain(self.second())
            .filter(|a| Exposure::of(Some(a)) == Exposure::Possible)
            .count()
    }

    pub(super) fn checks_accounting(&self, review: &Review, terms: &Terms) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Preparation {} · {} · {} · {}",
                self.inputs.number,
                terms.stage.label(),
                self.inputs.id,
                self.grant.name
            ),
            review.approval_standing(self),
            format!("Grant inputs SHA-256 {}", self.grant.inputs_sha256),
            format!(
                "Plan revision SHA-256 {} · assessment SHA-256 {}",
                self.basis.plan_sha256, self.basis.assessment.sha256
            ),
            format!(
                "Approval SHA-256 {} · agent selection revision {}",
                self.basis.decision_sha256, terms.agents_revision
            ),
            format!(
                "Owner {} · build {} · deadline {} Unix ms · parallelism {}",
                diagnostic(&self.owner, 128),
                diagnostic(&self.build, 128),
                self.deadline_ms,
                terms.parallel
            ),
            format!(
                "Potentially billed {} · billed amount unknown",
                self.billed()
            ),
        ];

        if let Some(binding) = &terms.interface {
            lines.push(format!(
                "Generated · submission SHA-256 {}\nDeclaration SHA-256 {} · guide SHA-256 {}",
                binding.submission_sha256, binding.declaration_sha256, binding.guide_sha256
            ));
        }

        lines.extend(recipients(&self.inputs, terms));
        lines.extend(self.assignments(review, true));

        if let Some(retired) = &self.retired {
            lines.push(format!(
                "Stopped at {} Unix ms because {}",
                retired.at_ms,
                retired.reason.describe()
            ));
        }

        if let Some(draft) = &self.draft {
            lines.push(format!(
                "Source SHA-256 {} · submission SHA-256 {}",
                draft.source_sha256, draft.submission_sha256
            ));
        }

        if let Some(products) = &self.products {
            for receipt in products.receipts.iter().flatten() {
                lines.push(format!("Recorded reply SHA-256 {receipt}"));
            }
        }

        lines
    }

    pub(super) fn assignments(&self, review: &Review, details: bool) -> Vec<String> {
        self.reports(if details {
            View::Details(review)
        } else {
            View::Summary(review)
        })
    }

    pub(super) fn author_calls(&self, offline: bool) -> Vec<String> {
        let Some(terms) = &self.inputs.generated else {
            return vec![self.single_call(offline, true)];
        };
        let mut lines = vec![format!(
            "Preparation {} · {} · Potentially billed {} · billed amount unknown",
            self.inputs.number,
            terms.stage.label(),
            self.billed()
        )];
        lines.extend(recipients(&self.inputs, terms));
        lines.extend(self.reports(View::Calls { offline }));
        lines
    }

    fn reports(&self, view: View<'_>) -> Vec<String> {
        let mut lines = Vec::new();

        if self.products.as_ref().is_some_and(|p| p.settings_changed) {
            lines.push(
                "Stopped because the approved agent settings could no longer be verified.".into(),
            );
        }

        let first = match self.inputs.stage() {
            Some(Stage::Design) => Assignment::ContractDesigner,
            Some(Stage::Controls) => Assignment::ControlAuthor,
            Some(Stage::Validate) => Assignment::ControlReviewer,
            _ => Assignment::Evaluator,
        };

        self.report(first, self.attempt.as_ref(), view, &mut lines);

        if self.inputs.stage() == Some(Stage::Both) {
            self.report(Assignment::ControlAuthor, self.second(), view, &mut lines);
        }

        lines
    }

    fn report(
        &self,
        role: Assignment,
        attempt: Option<&Attempt<Validation>>,
        view: View<'_>,
        lines: &mut Vec<String>,
    ) {
        let label = match role {
            Assignment::ContractDesigner => "Designer",
            Assignment::ControlAuthor => "Controls",
            Assignment::ControlReviewer => "Independent reviewer",
            Assignment::Evaluator => "Evaluator",
        };

        let Some(attempt) = attempt else {
            let state = match (self.stop, view.offline()) {
                (None, false) => "queued",
                _ => "not sent",
            };

            lines.push(format!("{label} · {state}"));
            return;
        };
        let billed = Exposure::of(Some(attempt)) == Exposure::Possible;

        let sent = if billed {
            "delivery possible"
        } else {
            "no prompt sent"
        };

        let Some(done) = &attempt.completion else {
            lines.push(view.missing_reply(label, sent, self.stop));
            return;
        };

        let state = outcome(done.validation);

        let late = if attempt.late {
            " · historical only, not counted"
        } else {
            ""
        };

        // Keep provider data, including model identifiers and free text,
        // off the controls summary. Numbered history retains the details.
        if let View::Summary(review) = view {
            lines.push(format!(
                "{label} · {state}{late} · {sent} · {}",
                done.status
            ));

            if role == Assignment::ContractDesigner
                && done.validation == Validation::InvalidReply
                && let Ok(text) = &done.message
            {
                self.public_issue(review, text, lines);
            }

            return;
        }

        lines.push(format!(
            "{label} · {state}{late} · {sent} · {} · {} ms · observed model {} · {}",
            done.status,
            done.elapsed_ms,
            diagnostic(
                done.observation
                    .observed_model
                    .as_deref()
                    .unwrap_or("unknown"),
                128
            ),
            Usage::describe(done.observation.usage)
        ));
        done.provider_details(lines);

        // No parent plan means we cannot interpret even a public reply.
        let View::Details(review) = view else {
            return;
        };

        match &done.message {
            Err(error) => lines.push(format!("  {error}")),
            Ok(_) if role == Assignment::ControlReviewer => {}
            Ok(_) if role == Assignment::ControlAuthor => {
                if done.validation != Validation::Controls {
                    lines.push(format!(
                        "  See controls {} for the private reply and problem.",
                        self.inputs.number
                    ));
                }
            }
            Ok(_)
                if matches!(
                    done.validation,
                    Validation::Evaluator | Validation::Contract
                ) => {}
            Ok(text) => self.public_issue(review, text, lines),
        }
    }

    fn public_issue(&self, review: &Review, text: &str, lines: &mut Vec<String>) {
        if let Ok(request) = self.rebuild(review)
            && let Some(issue) = generated::issue(&request, text)
        {
            lines.push(field("  Agent response", &issue));
        }
    }
}

fn outcome(validation: Validation) -> &'static str {
    match validation {
        Validation::Evaluator => "draft received",
        Validation::Contract => "contract received",
        Validation::Controls => "proposed cases received",
        Validation::Reviewed => "answers received",
        Validation::Hint => "independence in doubt",
        Validation::Clarification => "clarification requested",
        Validation::Inability => "unable to complete",
        Validation::Oversized => "reply exceeds 32 KiB",
        Validation::Failed => "provider attempt failed",
        _ => "reply refused",
    }
}
