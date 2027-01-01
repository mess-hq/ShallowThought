//! Compare saved replies in the order asked. Trusted labels stay outside
//! the indented words of an agent. No call summarizes them.

use rusqlite::Connection;

use super::{
    super::{
        contract::{Basis, Citation, GRANT, Material, Reply, Validation},
        journal::Rounds,
        record::Record,
    },
    plural,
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

impl Rounds {
    pub(in crate::experiment::planning::review) fn calls_without_plan(
        db: &Connection,
        draft: &str,
        proposal: Option<&str>,
        offline: bool,
    ) -> Result<Vec<String>, Error> {
        let mut lines = Vec::new();
        let calls = Self::recover(db, draft, proposal, 0)?;

        for round in calls.iter().filter(|r| r.outstanding()) {
            lines.push(call_label(&round.inputs.id, round.stop, offline));
            lines.extend(round.accounting(offline));
        }

        Ok(lines)
    }
}

impl Review {
    /// On damage let the reader explain why a later round cannot be read.
    pub fn round_missing(&self, number: usize) -> bool {
        self.rounds.problem.is_none() && !(1..=self.rounds.list.len()).contains(&number)
    }

    /// A saved round by number. Reading one needs no settings or provider.
    pub fn perspectives(&self, number: usize) -> String {
        let Some(round) = number
            .checked_sub(1)
            .and_then(|index| self.rounds.list.get(index))
        else {
            return self.rounds.problem.as_deref().map_or_else(
                || "No such perspectives round. See the review view for saved rounds.".into(),
                |reason| diagnostic(reason, 512),
            );
        };

        let mut lines = vec![
            round.title(self.number()),
            field("Question", &round.inputs.question),
        ];

        if !round.presents(self.offline) {
            lines.extend(round.progress(self.offline));
            lines.push("Answers appear together once the round settles.".into());
            return lines.join("\n");
        }

        for (index, name) in round.inputs.terms.names().into_iter().enumerate() {
            match round.reply(index, self) {
                Some(reply) => reply.details(name, &mut lines),
                None => lines.push(format!("{name} · {}", round.status(index, self.offline))),
            }
        }

        lines.push(round.outcome(self));
        lines.push(Material::of(self).describe());
        lines.push("Agents answered separately. Agreement is not an independent measurement. Corrections require a separate request.".into());
        lines.extend(round.accounting(self.offline));
        lines.join("\n")
    }

    /// The latest round, short enough to sit under the plan.
    pub(in crate::experiment::planning::review) fn latest_round(&self) -> Option<String> {
        if let Some(reason) = &self.rounds.problem {
            let mut shown = diagnostic(reason, 512);

            if self.rounds.unsettled(self.offline).is_some() {
                shown.push_str(
                    "\nIts call is unsettled. Account for the process and cost. Do not retry.",
                );
            }

            return Some(shown);
        }

        let round = self.rounds.list.last()?;
        let mut lines = vec![
            round.title(self.number()),
            short("Question", &round.inputs.question),
        ];

        if !round.presents(self.offline) {
            lines.extend(round.progress(self.offline));
            return Some(lines.join("\n"));
        }

        for (index, name) in round.inputs.terms.names().into_iter().enumerate() {
            match round.reply(index, self) {
                Some(Reply::Hypothesis {
                    explanation,
                    weakened_by,
                    ..
                }) => {
                    lines.push(short(name, &explanation));
                    lines.push(format!("  {}", short("Would weaken it", &weakened_by)));
                }
                Some(Reply::Unknown { reason }) => {
                    lines.push(short(&format!("{name} · unknown"), &reason));
                }
                None => lines.push(format!("{name} · {}", round.status(index, self.offline))),
            }
        }

        lines.push(round.outcome(self));

        if Material::of(self).basis() == Basis::Brief {
            lines.push(
                "Basis · researcher-provided brief. No source or measurement was quoted.".into(),
            );
        }

        lines.push(format!(
            "The perspectives view for round {} includes predictions, quotes and accounting.",
            round.inputs.number
        ));
        Some(lines.join("\n"))
    }

    pub(in crate::experiment::planning::review) fn round_history(&self) -> Vec<String> {
        let mut lines = Vec::new();

        for round in &self.rounds.list {
            lines.push(round.title(self.number()));
            lines.push(field("Question", &round.inputs.question));
            lines.extend(round.accounting(self.offline));
        }

        if let Some(reason) = &self.rounds.problem {
            lines.push(diagnostic(reason, 512));
        }

        // The round's own record can establish attempts independently
        // of the plan. Do not show its answers as evidence for this plan.
        for round in &self.rounds.accounting_only {
            lines.push("Round cannot be verified against this plan. Call accounting only.".into());
            lines.extend(round.accounting(self.offline));
        }

        lines
    }
}

impl Reply {
    fn details(&self, name: &str, lines: &mut Vec<String>) {
        match self {
            Self::Hypothesis {
                explanation,
                citations,
                prediction,
                weakened_by,
            } => {
                lines.push(field(
                    &format!("{name} · proposed explanation"),
                    explanation,
                ));
                lines.push(field(&format!("{name} · prediction"), prediction));
                lines.push(field(
                    &format!("{name} · smallest observation that would weaken it"),
                    weakened_by,
                ));

                for citation in citations {
                    let (origin, claim, label, quote) = match &citation.0 {
                        Citation::Source(o) => (
                            format!("{} lines {}–{}", o.source_id, o.first, o.last),
                            &o.claim,
                            "Checked quote".into(),
                            &o.quote,
                        ),
                        Citation::Brief(p) => (
                            format!("the brief's {}", p.field.name()),
                            &p.claim,
                            format!("Checked quote · researcher-provided {}", p.field.name()),
                            &p.quote,
                        ),
                    };

                    lines.push(field(&format!("{name} · claim from {origin}"), claim));
                    lines.push(field(&label, quote));
                }
            }
            Self::Unknown { reason } => {
                lines.push(field(&format!("{name} · unknown"), reason));
            }
        }
    }
}

impl Record {
    fn title(&self, current: usize) -> String {
        let asked = self.stamp.revision;
        let mut title = format!("Perspectives {} on plan v{asked}", self.inputs.number);

        if asked != current {
            title.push_str(&format!(" · the plan is now v{current}"));
        }

        title
    }

    /// Show no answer while a sibling can still settle. After a loss, the
    /// answers that did arrive stay visible.
    fn presents(&self, offline: bool) -> bool {
        offline || !self.held() || self.stop == Some(Stop::Uncertain)
    }

    fn progress(&self, offline: bool) -> Vec<String> {
        self.inputs
            .terms
            .names()
            .into_iter()
            .enumerate()
            .map(|(index, name)| format!("  {name} · {}", self.status(index, offline)))
            .collect()
    }

    fn status(&self, index: usize, offline: bool) -> &'static str {
        let Some(attempt) = self.attempts.get(index) else {
            return if self.stop.is_none() && !offline {
                "queued"
            } else {
                "not started"
            };
        };

        let Some(done) = &attempt.completion else {
            return match self.stop {
                Some(Stop::Accounted) => "accounted for. Its result and cost stay unknown",
                _ if offline || self.stop == Some(Stop::Uncertain) => {
                    "owner lost or cleanup uncertain. Its result and cost are unknown"
                }
                Some(_) => "stopping",
                None if attempt.sent_ms.is_none() => "checking login",
                None => "asked",
            };
        };

        if self.exposure(index) == Exposure::Unsent {
            return "stopped before the prompt was sent";
        }

        match done.validation {
            Validation::Hypothesis | Validation::Unknown if attempt.late => {
                "replied after the round stopped. Not counted"
            }
            Validation::Hypothesis => "hypothesis saved",
            Validation::Unknown => "unknown",
            Validation::InvalidReply => "invalid reply or citation",
            Validation::Oversized => "reply too large",
            Validation::Failed => "provider attempt failed",
        }
    }

    fn outcome(&self, review: &Review) -> String {
        let total = self.inputs.terms.calls;
        let replies: Vec<_> = (0..total).filter_map(|i| self.reply(i, review)).collect();
        let unknown = replies
            .iter()
            .filter(|r| matches!(r, Reply::Unknown { .. }))
            .count();
        let mut parts = vec![format!(
            "{} of {total} {}",
            replies.len(),
            if total == 1 { "reply" } else { "replies" }
        )];

        if unknown > 0 {
            parts.push(format!("{unknown} answered unknown"));
        }

        if replies.len() < total {
            parts.push("incomplete coverage".into());
        }

        match self.stop {
            Some(Stop::Cancelled) => parts.push("cancelled".into()),
            Some(Stop::Expired) => parts.push("deadline expired".into()),
            Some(Stop::Interrupted) => parts.push("interrupted".into()),
            _ => {}
        }

        parts.push("cause unresolved".into());
        parts.push(format!("plan v{} unchanged", self.stamp.revision));
        parts.join(" · ")
    }

    fn accounting(&self, offline: bool) -> Vec<String> {
        let terms = &self.inputs.terms;

        let count = |wanted| {
            (0..terms.calls)
                .filter(|&i| self.exposure(i) == wanted)
                .count()
        };

        let mut lines = vec![
            format!(
                "{} · {GRANT} · up to {} {} · up to {} at once · {} seconds shared",
                self.inputs.id,
                terms.calls,
                plural(terms.calls, "call"),
                terms.parallel,
                terms.seconds
            ),
            format!(
                "Common input SHA-256 {} · deadline {} Unix ms",
                self.inputs.stdin_sha256, self.deadline_ms
            ),
            format!(
                "Potentially billed {} · stopped before sending {} · not started {} · billed amount unknown",
                count(Exposure::Possible),
                count(Exposure::Unsent),
                count(Exposure::Unstarted)
            ),
        ];

        for (index, assignment) in terms.assignments.iter().enumerate() {
            let recipient = &assignment.recipient;
            lines.push(format!(
                "{} · {} · cost rating {} · {}",
                recipient.profile,
                recipient.runtime.description(),
                assignment.cost.name(),
                self.status(index, offline)
            ));
            let Some(attempt) = self.attempts.get(index) else {
                continue;
            };
            let Some(done) = &attempt.completion else {
                lines.push("  Elapsed time, observed model and usage unknown.".into());
                continue;
            };
            let seen = &done.observation;
            lines.push(format!(
                "  {} · {} ms · observed model {} · {}",
                done.status,
                done.elapsed_ms,
                diagnostic(seen.observed_model.as_deref().unwrap_or("unknown"), 128),
                Usage::describe(seen.usage)
            ));
            done.provider_details(&mut lines);

            if let Err(reason) = done.message {
                lines.push(format!("  {reason}"));
            }
        }

        lines
    }
}
