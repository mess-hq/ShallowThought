//! The returning engineer sees what is still missing without exposing
//! hidden answers. A numbered read ends at that preparation.

use super::{
    super::{
        Action, Error, History,
        contract::Validation,
        generated::{self, Product},
        record::damaged,
        validation::{Assessment, Decision},
    },
    Part, Record, Review, Stage, diagnostic, validation,
};
use crate::experiment::planning::render::{field, quote};

impl Review {
    pub(super) fn generated_read(&self, record: &Record, part: Part, numbered: bool) -> String {
        let Ok(n) = usize::try_from(record.inputs.number) else {
            return damaged().to_string();
        };
        let Some(prefix) = self.preparations.list.get(..n) else {
            return damaged().to_string();
        };
        let history = History::of(prefix, &record.basis);

        if matches!(part, Part::Source | Part::References | Part::Summary) {
            let selected = if numbered && record.draft.is_some() {
                Some(record)
            } else {
                history.evaluator
            };

            if let Some(draft) = selected {
                return self.read_draft(draft, part);
            }
        }

        let mut lines = self
            .preparations
            .problem
            .as_deref()
            .map(|reason| diagnostic(reason, 512))
            .into_iter()
            .collect::<Vec<_>>();

        if history.controls.is_some()
            && matches!(part, Part::Checks | Part::Validation | Part::Summary)
        {
            return self
                .validation_read(record, &history, prefix, part, lines)
                .unwrap_or_else(|e| e.to_string());
        }

        lines.push(self.approval_standing(record));

        match part {
            Part::Contract => lines.extend(contract(&history)),
            Part::Validation => lines.push(
                "No verified proposed controls at this preparation. Type evaluator checks.".into(),
            ),
            Part::Controls | Part::Blind => {
                let last = prefix.iter().rev().find(|r| {
                    r.basis == record.basis
                        && r.control_attempt().is_some()
                        && history
                            .design
                            .is_some_and(|d| d.inputs.number < r.inputs.number)
                });
                let selected = history.controls.or(last);
                lines.push(match selected {
                    Some(r) => self
                        .private_controls(r, part)
                        .unwrap_or_else(|e| e.to_string()),
                    None => "No proposed controls received for this interface.".into(),
                });
            }
            _ => lines.extend(self.progress(record, &history, prefix, None)),
        }

        lines.join("\n")
    }

    pub(super) fn draft_name(&self, draft: &Record) -> String {
        let number = self
            .preparations
            .list
            .iter()
            .take_while(|r| r.inputs.number <= draft.inputs.number)
            .filter(|r| r.draft.is_some())
            .count();
        format!("Draft {number}")
    }

    pub(super) fn progress(
        &self,
        record: &Record,
        history: &History<'_>,
        prefix: &[Record],
        assessment: Option<&Assessment>,
    ) -> Vec<String> {
        let pending =
            assessment.is_some_and(|a| a.decision == Decision::Pending && a.can_request());
        let decided = history.controls.is_some() && !pending;
        let mut lines = Vec::new();

        if !decided {
            let heading = history.evaluator.map_or_else(
                || format!("Preparation {}", record.inputs.number),
                |draft| self.draft_name(draft),
            );
            lines.push(format!("{heading} · Behavior unchecked"));

            if history.contract().is_some() {
                lines.push(format!(
                    "Public contract   Generated from approved plan v{}",
                    record.basis.revision
                ));
            } else {
                lines.push("Public contract   No usable proposal yet".into());
            }
        }

        if let Some(draft) = history.evaluator {
            if !decided {
                lines.push(format!(
                    "Evaluator         Saved as text · preparation {}",
                    draft.inputs.number
                ));
            }
        } else {
            lines.push("Evaluator         No counted draft".into());
        }

        if !decided {
            if let Some(cases) = history.controls.and_then(Record::proposed) {
                lines.push(format!(
                    "Controls          {} proposed · independent validation pending",
                    cases.mapping.len()
                ));
            } else {
                lines.push("Controls          No counted proposal".into());
            }
        }

        if let Some(frozen) = history.contract()
            && let Ok(duties) = generated::collector(&frozen.files)
        {
            let duty = if duties.len() == 1 { "duty" } else { "duties" };
            lines.push(format!(
                "Collector         {} open {duty} · type evaluator contract for details",
                duties.len()
            ));
        }

        let work = validation::work(prefix, record, assessment);
        lines.push(format!("Work              {work} · 0 builds · 0 trials"));
        lines.push("Counts possible deliveries for this approval. Billed amount unknown.".into());

        if !decided {
            lines.push("Qualification unavailable. No experiment authorized.".into());
            lines.push(format!("Before use        {}", record.before_use()));
            lines.extend(record.assignments(self, false));
        } else if record.basis.evaluator_review_required {
            lines.push("Your requested evaluator review is still required.".into());
        } else {
            lines.push("Evaluator review is optional because you did not request it.".into());
        }

        if history.controls.is_none() {
            lines.push(format!("Next              {}", self.checks_next(record)));
        }

        lines
    }

    pub(super) fn checks_next(&self, record: &Record) -> &'static str {
        if self
            .preparation(None)
            .is_none_or(|r| r.inputs.id != record.inputs.id)
        {
            return "Type evaluator history to inspect the saved preparations.";
        }

        if self.preparations.unsettled(self.offline) == Some(&record.inputs.id) {
            return "Type A after accounting for all outstanding processes and costs.";
        }

        if record.blocks(self.offline) {
            return "Type L to check again. Closing this terminal leaves the owner in charge.";
        }

        if record.basis.loss(self).is_some() {
            return if self.handoff().is_ok() {
                "Type prepare checks for the current approval."
            } else {
                "Type history to inspect the plan and its decisions."
            };
        }

        if record.inputs.stage() == Some(Stage::Design)
            && record
                .attempt
                .as_ref()
                .and_then(|a| a.completion.as_ref())
                .is_some_and(|d| d.validation == Validation::Inability)
        {
            return "Type withdraw, then change to clarify the missing decision.";
        }

        match self.checks_action(false) {
            Ok(Action::Preview(Stage::Design)) => "Type prepare checks for a fresh design preview.",
            Ok(Action::Preview(Stage::Both)) => {
                "Type prepare checks to inspect both assignments before accepting this interface."
            }
            Ok(Action::Preview(Stage::Controls)) => {
                "Type prepare checks to preview only the missing control author."
            }
            Ok(Action::Preview(Stage::Evaluator)) => {
                "Type prepare checks to preview only the missing evaluator author."
            }
            Ok(Action::Read) => "Type evaluator contract to inspect the interface.",
            _ => "Type L to reload the plan.",
        }
    }

    fn private_controls(&self, record: &Record, part: Part) -> Result<String, Error> {
        let mut request = record.rebuild(self)?;

        if record.inputs.stage() == Some(Stage::Both) {
            request = request.controls()?;
        }

        let attempt = record.control_attempt().ok_or_else(damaged)?;
        let Some(done) = &attempt.completion else {
            return Ok("The control author has no recorded completion.".into());
        };
        let Ok(text) = &done.message else {
            return Ok("No control reply was received.".into());
        };

        if part == Part::Blind {
            if !attempt.late
                && let Ok(Product::Controls(proposal)) = Product::read(&request, text)
            {
                return Ok(field(
                    "Private blind input · local projection only",
                    &serde_json::to_string(&proposal.blind)?,
                ));
            }

            return Ok("No accepted synthetic records for blind review.".into());
        }

        let mut lines = vec!["PRIVATE · proposed answers as received".into()];

        if attempt.late {
            lines.push("Historical only. The reply did not count.".into());
        }

        if let Ok(Product::Controls(proposal)) = Product::read(&request, text) {
            lines.push("Proposed controls · independent validation pending at authoring. See evaluator validation.".into());
            lines.push(quote(&proposal.suite));
        } else if let Some(issue) = generated::issue(&request, text) {
            lines.push(field("No controls accepted", &issue));
            lines.push(quote(text));
        }

        Ok(lines.join("\n"))
    }
}

fn contract(history: &History<'_>) -> Vec<String> {
    let Some(frozen) = history.contract() else {
        let mut lines = vec!["No generated contract accepted. Type evaluator checks.".into()];

        if let Some(Ok(text)) = history.design.and_then(Record::message) {
            lines.push(field("Designer reply as received · not counted", text));
        }

        return lines;
    };
    let binding = &frozen.binding;
    vec![
        "Generated public contract · quantities_v1".into(),
        format!("Designer submission SHA-256 {}", binding.submission_sha256),
        field(
            &format!("Declaration SHA-256 {}", binding.declaration_sha256),
            &frozen.files.declaration,
        ),
        field(
            &format!("Guide SHA-256 {}", binding.guide_sha256),
            &frozen.files.guide,
        ),
        "Structure checked. Coverage of the intended question is unverified.".into(),
        "Reading spends nothing. No grants, builds or trials.".into(),
    ]
}
