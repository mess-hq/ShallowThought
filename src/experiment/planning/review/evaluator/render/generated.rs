//! The returning engineer sees what is still missing without exposing
//! hidden answers. A numbered read ends at that preparation.

use super::{
    super::{
        Action, Error, History,
        contract::Validation,
        generated::{self, Product},
        record::damaged,
    },
    Part, Record, Review, Stage, count, diagnostic,
};
use crate::experiment::planning::{
    record::Stop,
    render::{field, quote},
};

impl Review {
    pub(super) fn generated_read(&self, record: &Record, part: Part, numbered: bool) -> String {
        let Ok(n) = usize::try_from(record.inputs.number) else {
            return damaged().to_string();
        };
        let Some(prefix) = self.preparations.list.get(..n) else {
            return damaged().to_string();
        };
        let history = History::of(prefix, &record.basis);
        let mut lines = self
            .preparations
            .problem
            .as_deref()
            .map(|reason| diagnostic(reason, 512))
            .into_iter()
            .collect::<Vec<_>>();
        lines.push(self.standing(record));

        match part {
            Part::Contract => lines.extend(contract(&history)),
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
            Part::Source | Part::References | Part::Summary => {
                let selected = if numbered && record.draft.is_some() {
                    Some(record)
                } else {
                    history.evaluator
                };

                if let Some(draft) = selected {
                    lines.push(self.read_draft(draft, part));
                } else {
                    lines.extend(self.progress(record, &history, prefix));
                }
            }
            _ => lines.extend(self.progress(record, &history, prefix)),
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

    fn progress(&self, record: &Record, history: &History<'_>, prefix: &[Record]) -> Vec<String> {
        let heading = history.evaluator.map_or_else(
            || format!("Preparation {}", record.inputs.number),
            |draft| self.draft_name(draft),
        );
        let mut lines = vec![format!("{heading} · Behavior unchecked")];

        if history.contract().is_some() {
            lines.push(format!(
                "Public contract   Generated from approved plan v{}",
                record.basis.revision
            ));
        } else {
            lines.push("Public contract   No usable proposal yet".into());
        }

        if let Some(draft) = history.evaluator {
            lines.push(format!(
                "Evaluator         Saved as text · preparation {}",
                draft.inputs.number
            ));
        } else {
            lines.push("Evaluator         No counted draft".into());
        }

        if let Some(cases) = history.controls.and_then(Record::proposed) {
            lines.push(format!(
                "Controls          {} proposed · independent validation pending",
                cases.mapping.len()
            ));
        } else {
            lines.push("Controls          No counted proposal".into());
        }

        if let Some(frozen) = history.contract()
            && let Ok(duties) = generated::collector(&frozen.files)
        {
            lines.push(field("Collector", &duties.join("\n")));
        }

        let calls: usize = prefix
            .iter()
            .filter(|r| r.basis == record.basis && r.version == 3)
            .map(Record::billed)
            .sum();
        lines.extend([
            format!("Work              {} · 0 builds · 0 trials", count(calls,"authoring call")),
            "Includes possible deliveries. Billed amount unknown. Qualification unavailable. No experiment authorized.".into(),
            format!("Before use        {}", record.before_use()),
        ]);
        lines.extend(record.assignments(self));
        lines.push(format!("Next              {}", self.checks_next(record)));
        lines
    }

    fn checks_next(&self, record: &Record) -> &'static str {
        if self
            .preparation(None)
            .is_none_or(|r| r.inputs.id != record.inputs.id)
        {
            return "Type evaluator history to inspect the saved preparations.";
        }

        if record.outstanding() && (self.offline || record.stop == Some(Stop::Uncertain)) {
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
                    "Private blind input · no reviewer called",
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
            lines.push("Proposed controls · independent validation pending.".into());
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
        "Generated public contract · shared only for drafting · quantities_v1".into(),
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
