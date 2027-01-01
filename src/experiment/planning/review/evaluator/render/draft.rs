//! Read a saved preparation. The author's words are proposals. Limits,
//! permissions and the review requirement come from the approved record.

use super::{
    super::{
        contract::{By, Draft, references},
        record::Record,
    },
    author, inspect,
};
use crate::experiment::{
    escape::diagnostic,
    planning::{
        render::{field, numbered},
        review::Review,
    },
};

const UNCHECKED: &str = "Behavior unchecked · Nothing has run against the project";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::experiment) enum Part {
    Summary,
    Checks,
    Contract,
    Controls,
    Blind,
    Validation,
    Source,
    References,
    History,
}

impl Review {
    pub(in crate::experiment::planning::review) fn has_draft(&self) -> bool {
        self.preparations.list.iter().any(|r| r.draft.is_some())
    }

    pub(in crate::experiment::planning::review) fn has_qualification_history(&self) -> bool {
        !self.preparations.qualifications.is_empty()
    }

    #[cfg(test)]
    pub fn has_preparations(&self) -> bool {
        !self.preparations.list.is_empty() || self.preparations.problem.is_some()
    }

    /// Reading a saved preparation needs no service, settings or checkout.
    pub fn evaluator(&self, number: Option<usize>, part: Part) -> String {
        if part == Part::Checks {
            return self.checks(number);
        }

        let list = &self.preparations.list;
        let problem = self.preparations.problem.as_deref();

        if part == Part::History && number.is_none() {
            return self.preparations_read();
        }

        let Some(record) = self.preparation(number) else {
            return match problem {
                Some(reason) => self.damaged_history(reason, true).join("\n"),
                None if list.is_empty() => {
                    "No evaluator has been prepared. Preparation requires an approved, supported plan."
                        .into()
                }
                None => {
                    "No such evaluator preparation. The preparations view lists saved records.".into()
                }
            };
        };

        if record.version >= 3 && part != Part::History {
            return self.generated_read(record, part, number.is_some());
        }

        if matches!(
            part,
            Part::Contract | Part::Controls | Part::Blind | Part::Validation
        ) {
            return "No generated contract or proposed controls for this preparation. See the checks view.".into();
        }

        if part == Part::History {
            let mut lines: Vec<_> = problem
                .map(|reason| diagnostic(reason, 512))
                .into_iter()
                .collect();

            if let Some(entries) = self.preparations.qualifications.get(&record.inputs.number) {
                lines.extend(entries.iter().rev().cloned());
            }

            lines.extend(record.accounting(self));
            lines.extend(self.refusal(record));

            if record.inputs.stage() == Some(super::Stage::Validate) {
                lines.push(format!(
                    "See validation {} for the private evidence.",
                    record.inputs.number
                ));
                return lines.join("\n");
            }

            let shown = record
                .rebuild(self)
                .and_then(|request| inspect(&record.inputs, &request));
            lines.push(shown.unwrap_or_else(|error| diagnostic(&error.to_string(), 512)));
            return lines.join("\n");
        }

        self.read_draft(record, part)
    }

    pub(super) fn read_draft(&self, record: &Record, part: Part) -> String {
        let title = if record.version >= 3 && record.draft.is_some() {
            format!(
                "{} · {UNCHECKED} · preparation {}",
                self.draft_name(record),
                record.inputs.number
            )
        } else if record.draft.is_some() {
            record.headline(self)
        } else {
            record.title(self.offline)
        };

        let mut lines = vec![title, self.standing(record)];

        // The digests above were checked against these bytes on this read.
        match (record.evaluator(self), part) {
            (Some(draft), Part::Source) => lines.push(record.source(&draft)),
            (Some(draft), Part::References) => self.mapping(record, &draft, &mut lines),
            (Some(draft), _) => self.claims(record, &draft, &mut lines),
            (None, _) => lines.extend(record.shortfall(self, true)),
        }

        lines.extend(
            self.preparations
                .problem
                .as_deref()
                .map(|reason| diagnostic(reason, 512)),
        );
        lines.join("\n")
    }

    /// A few lines under the plan.
    pub(in crate::experiment::planning::review) fn latest_preparation(&self) -> Option<String> {
        let mut lines = match &self.preparations.problem {
            Some(reason) => vec![diagnostic(reason, 512)],
            None => {
                let record = self.preparations.list.last()?;

                if record.version >= 3 {
                    return Some(self.checks(None));
                }

                vec![
                    format!("Evaluator · {}", record.headline(self)),
                    self.standing(record),
                    "See the evaluator view.".into(),
                ]
            }
        };

        if self.preparations.unsettled(self.offline).is_some() {
            lines.push(
                "Its call is unsettled. Account for the process and cost. Do not retry.".into(),
            );
        }

        Some(lines.join("\n"))
    }

    pub(in crate::experiment::planning::review) fn preparation_history(&self) -> Vec<String> {
        if let Some(reason) = &self.preparations.problem {
            return self.damaged_history(reason, true);
        }

        self.preparations
            .list
            .iter()
            .flat_map(|record| record.accounting(self))
            .collect()
    }

    pub(super) fn damaged_history(&self, reason: &str, details: bool) -> Vec<String> {
        let mut lines = vec![diagnostic(reason, 512)];
        let saved = &self.preparations;

        if let Some(last) = saved.list.last() {
            lines.push(format!(
                "Only numbered reads through preparation {} are available. See preparations {}.",
                last.inputs.number, last.inputs.number
            ));

            lines.extend(
                (last.held() || last.outstanding()).then(|| last.call_accounting(self, details)),
            );
        }

        for record in saved.unlisted() {
            lines.push(
                "Preparation cannot be verified against this plan. Call accounting only.".into(),
            );
            lines.push(record.call_accounting(self, details));
        }

        lines
    }

    fn refusal(&self, record: &Record) -> Option<String> {
        if let (Some(Err(_)), Some(Ok(text))) = (record.reply(self), record.message()) {
            return Some(field(
                &format!("{} · refused reply as received", record.name()),
                text,
            ));
        }

        None
    }

    fn preparations_read(&self) -> String {
        let mut lines = self.preparation_history();

        if self.preparations.problem.is_none() {
            lines.extend(
                self.preparations
                    .list
                    .iter()
                    .filter_map(|record| self.refusal(record)),
            );
        }

        if lines.is_empty() {
            return "No evaluator has been prepared.".into();
        }

        lines.join("\n")
    }

    // A late draft can share a preparation with timely controls. Only
    // the individual draft view should describe that draft as unusable.
    pub(super) fn standing(&self, record: &Record) -> String {
        if record.draft.is_some() && !record.counted() && record.basis.loss(self).is_none() {
            let status =
                "Historical · it arrived after its call was stopped. It can never be used.";

            if record.inputs.correction.is_some() {
                return format!("{status}\nNext · {}", record.advice(self));
            }

            return status.into();
        }

        self.approval_standing(record)
    }

    pub(super) fn approval_standing(&self, record: &Record) -> String {
        let basis = &record.basis;

        if let Some(loss) = basis.loss(self) {
            return format!(
                "Historical · {}. Kept for reading. It can never be used again.",
                loss.describe()
            );
        }

        format!("For approved plan v{} · {}", basis.revision, basis.decision)
    }

    fn claims(&self, record: &Record, draft: &Draft, lines: &mut Vec<String>) {
        let status = if self.qualification_status(record.inputs.number).is_some() {
            "Proposed by the author · results cover only the assigned inputs"
        } else {
            "Proposed by the author · nobody has checked these claims"
        };

        lines.extend([
            status.into(),
            field("Checks", &draft.checks),
            field("Can answer", &draft.can_answer),
        ]);
        let inputs: Vec<_> = draft
            .inputs
            .iter()
            .map(|i| format!("{} ({}) · {}", i.0.name, i.0.unit, i.0.description))
            .collect();
        lines.push(field("Expected inputs", &inputs.join("\n")));
        lines.push(field("Missing data", &draft.missing_data));

        if let (Some(approved), Some(critique)) = (
            self.revision(record.basis.revision),
            self.assessment(record.basis.revision),
        ) {
            let plan = &approved.plan;
            lines.extend([
                format!(
                    "From approved plan v{} · the author cannot change these",
                    record.basis.revision
                ),
                field(
                    "Still open · methodology limits",
                    &critique.assessment.limits,
                ),
                field("Still open · unknowns", &plan.unknowns),
                field("Constraints", &plan.constraints),
                field("Assumptions", &plan.assumptions),
                field("Resources", &plan.resources),
                format!("Before use    {}", record.before_use()),
                field(
                    "Before run    A separate grant, a budget and these permissions",
                    &plan.permissions,
                ),
            ]);
        }

        lines.extend(record.identity());
        lines.push(
            "Related views · checks, source, references and preparations. Append a number for an earlier preparation.".into(),
        );
    }

    fn mapping(&self, record: &Record, draft: &Draft, lines: &mut Vec<String>) {
        let Some(approved) = self.revision(record.basis.revision) else {
            return;
        };

        for (path, text) in references(&approved.plan) {
            lines.push(field(&format!("{path} · approved text"), text));

            for entry in draft.coverage.iter().filter(|c| c.0.plan == path) {
                lines.push(match &entry.0.by.0 {
                    By::Source { first, last } => {
                        let cited: String = draft
                            .source
                            .split_inclusive('\n')
                            .skip(first - 1)
                            .take(last - first + 1)
                            .collect();
                        format!(
                            "  Author points to source lines {first}–{last}{}",
                            numbered(&cited, *first)
                        )
                    }
                    By::Owner { duty } => {
                        field("  Author leaves this to the experiment owner", duty)
                    }
                });
            }
        }

        lines.push(
            "A reference shows where the author claims to handle a text. It does not show that the lines do so."
                .into(),
        );
    }
}

impl Record {
    fn headline(&self, review: &Review) -> String {
        if let Some(status) = review.qualification_status(self.inputs.number) {
            format!(
                "{} · {status} · See the checks view for details.",
                self.name()
            )
        } else if self.draft.is_some() {
            self.title(review.offline)
        } else {
            self.outcome(review)
        }
    }

    fn title(&self, offline: bool) -> String {
        let name = self.name();

        if self.draft.is_some() {
            format!("{name} · {UNCHECKED}")
        } else if self.blocks(offline) {
            format!("{name} · No evaluator draft yet")
        } else {
            format!("{name} · No evaluator draft")
        }
    }

    pub(super) fn before_use(&self) -> &'static str {
        if self.basis.evaluator_review_required {
            "Independent checks and your requested evaluator review"
        } else if crate::experiment::reviewed_controls::requires_review(
            self.basis.evaluator_review_required,
            self.inputs.bound_plan(),
        ) {
            "Independent checks and the evaluator review required by this plan"
        } else {
            "Independent checks. Evaluator review is optional because you did not request it"
        }
    }

    fn identity(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "Author {} · {}",
            author(&self.inputs.settings),
            self.inputs.id
        )];
        lines.extend(self.draft.as_ref().map(|digests| {
            format!(
                "Source SHA-256 {}\nSubmission SHA-256 {}",
                digests.source_sha256, digests.submission_sha256
            )
        }));
        lines
    }

    fn source(&self, draft: &Draft) -> String {
        let mut shown = format!(
            "Go source as text · {} lines · {} B\n{}",
            draft.lines(),
            draft.source.len(),
            self.identity().join("\n")
        );
        shown.push_str(&super::numbered_program(&draft.source));
        shown
    }
}
