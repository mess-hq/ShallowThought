//! What the reviewed controls could challenge. The author has no say in
//! selecting them, and a plan match alone says nothing about compatibility.

use super::{super::Action, CURRENT_PLAN, Record, interface};
use crate::experiment::{
    escape::diagnostic, planning::review::Review, reviewed_controls::Reviewed,
};

const READ: &str = "This read    No grant issued · 0 builds · 0 trials · 0 model calls";

impl Review {
    pub(super) fn missing_checks(&self) -> String {
        let next = match self.checks_action(false) {
            Ok(Action::Preview(_)) => format!(
                "{CURRENT_PLAN}\nType prepare checks to preview one contract designer. Sending the two author requests needs separate confirmation after design.\nType prepare to preview one generic author call instead."
            ),
            Ok(_) => format!(
                "{CURRENT_PLAN}\nType prepare to preview one author call. Sending it needs separate confirmation."
            ),
            Err(error) => format!(
                "Preparation unavailable · {}. Type history to inspect the proposal and its decisions.",
                diagnostic(&error.to_string(), 512)
            ),
        };

        format!("No evaluator has been prepared.\n{next}\n{READ}")
    }

    pub(super) fn checks(&self, record: &Record) -> String {
        let number = record.inputs.number;
        let mut lines = Vec::new();

        if let Some(problem) = &self.preparations.problem {
            lines.push(diagnostic(problem, 512));
        }

        if record.basis.loss(self).is_some() || (record.draft.is_some() && !record.counted()) {
            lines.push(self.standing(record));
        }

        if record.draft.is_none() {
            lines.push(format!("Preparation {number} · No evaluator draft"));
            lines.extend(record.shortfall(self));
            lines.push(record.author_request());
            lines.push(READ.into());
            return lines.join("\n");
        }

        lines.push(format!(
            "Draft {number} · Approved plan v{} · Behavior unchecked",
            record.basis.revision
        ));

        lines.push(record.author_request());
        lines.extend(record.controls(self.controls_for(record)));

        let next = if record.inputs.binding.is_some() {
            format!("Type evaluator {number} history for the recorded request and schema.")
        } else {
            format!(
                "Type evaluator {number} refs for the author’s mapping or evaluator {number} for constraints and open permissions."
            )
        };

        lines.extend([
            "Execution    Unavailable. Isolation after owner loss is unproven.".into(),
            format!("Before use   {}", record.before_use()),
            READ.into(),
            format!("Next         {next}"),
        ]);
        lines.join("\n")
    }
}

impl Record {
    fn author_request(&self) -> String {
        let detail = match &self.inputs.binding {
            Some(binding) if self.draft.is_some() && self.counted() => {
                format!("Included the {}", interface(binding))
            }
            Some(binding) => format!("{} · {}", self.delivery(), interface(binding)),
            None => format!("{} · generic v1 without a public contract", self.delivery()),
        };

        format!("Author request   {detail}")
    }

    pub(in super::super) fn controls(&self, current: Option<&Reviewed>) -> Vec<String> {
        let Some(controls) = current else {
            return vec!["Controls     No reviewed controls match this exact plan.".into()];
        };

        let active = match controls.verified() {
            Ok(active) => active,
            Err(reason) => return vec![format!("Controls     Unavailable · {reason}.")],
        };

        if self
            .inputs
            .binding
            .as_ref()
            .is_some_and(|old| *old != active)
        {
            return vec![format!(
                "Current      {}. This differs from the recorded interface. Today’s cases are not assigned to this draft.",
                interface(&active)
            )];
        }

        let mut lines = vec![
            format!(
                "Controls     {} synthetic cases match this plan · would need 1 build and up to {} trials",
                controls.count, controls.count
            ),
            format!("Challenge    {}", controls.challenge),
            format!("Limit        {}", controls.collector),
        ];

        if self.inputs.binding.is_none() {
            lines.push("Gap          The v1 author request did not bind this draft to the controls’ input and output contract.".into());
        }

        lines
    }
}
