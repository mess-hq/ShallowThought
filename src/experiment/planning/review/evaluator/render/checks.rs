//! Read only verified facts. The private association and runner are absent
//! in the release, even for a recognized plan and a counted author reply.

use super::{
    super::{
        Action,
        qualification::{Assessment, Catalog, Obstacle},
    },
    CURRENT_PLAN, Part, Record, Review, diagnostic, interface,
};

const READ: &str = "This read    No grant issued · 0 builds · 0 trials · 0 model calls";

impl Review {
    pub(super) fn checks(&self, number: Option<usize>) -> String {
        let assessment = self.qualification(number, None);
        let Some(record) = assessment.record else {
            return format!("{}\n{READ}", self.no_record());
        };

        if record.inputs.generated.is_some() {
            // Preserve the independent review and one-role recovery advice
            // from this prefix, including after a later review has settled.
            let mut progress = self.generated_read(record, Part::Checks, number.is_some());

            if let Err(why @ Obstacle::Generated) = assessment.eligible {
                progress.push_str(&format!("\n{why}."));
            }

            return format!("{progress}\n{READ}");
        }

        self.author_checks(record, assessment)
    }

    fn no_record(&self) -> String {
        match &self.preparations.problem {
            Some(problem) => self.damaged_history(problem, false).join("\n"),
            None if self.preparations.list.is_empty() => self.missing_checks(),
            None => "No such evaluator preparation. Type evaluator history to list them.".into(),
        }
    }

    fn author_checks(&self, record: &Record, assessment: Assessment<'_>) -> String {
        let mut lines = Vec::new();

        if let Some(problem) = &self.preparations.problem {
            lines.push(diagnostic(problem, 512));
        }

        if record.basis.loss(self).is_some() || (record.draft.is_some() && !record.counted()) {
            lines.push(self.standing(record));
        }

        let n = record.inputs.number;
        let earlier = self.earlier(record);

        if record.draft.is_none() {
            lines.push(format!(
                "Preparation {n} · No evaluator draft · Qualification on hold"
            ));
            lines.extend(record.shortfall(self, false));
            lines.extend([record.author_request(), earlier, READ.into()]);
            return lines.join("\n");
        }

        lines.push(format!(
            "Draft {n} · Approved plan v{} · Behavior unchecked · Qualification on hold",
            record.basis.revision
        ));
        lines.push(record.author_request());
        lines.extend(assessment.catalog.lines());

        lines.extend(assessment.blockers());

        // A historical generic draft still lacks its original binding.
        if record.inputs.binding.is_none() {
            lines.push(format!("Gap          {}.", Obstacle::Generic));
        }

        let next = if record.inputs.binding.is_some() {
            format!("Type evaluator {n} history for the recorded request and schema.")
        } else {
            format!(
                "Type evaluator {n} refs for the author’s mapping or evaluator {n} for constraints and open permissions."
            )
        };

        lines.extend([
            format!("Before use   {}", record.before_use()),
            earlier,
            READ.into(),
            format!("Next         {next}"),
        ]);
        lines.join("\n")
    }

    fn earlier(&self, record: &Record) -> String {
        let prefix = self
            .preparations
            .list
            .iter()
            .take_while(|r| r.inputs.number <= record.inputs.number);
        let calls = prefix
            .filter(|r| r.basis == record.basis)
            .map(Record::billed)
            .sum();
        format!(
            "Earlier      {} under this approval · billed amount unknown",
            super::count(calls, "possible authoring call")
        )
    }

    fn missing_checks(&self) -> String {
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

        format!("No evaluator has been prepared. Qualification on hold.\n{next}")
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

        format!("Author       {detail}")
    }
}

impl Assessment<'_> {
    fn blockers(&self) -> Vec<String> {
        let Err(why) = &self.eligible else {
            return Vec::new();
        };

        match why {
            Obstacle::Unassigned if self.runner.is_none() => vec![
                format!("Blocked      {why}."),
                format!("Runner       {}.", Obstacle::Unavailable),
            ],
            Obstacle::Unassigned
            | Obstacle::Unavailable
            | Obstacle::Replaced
            | Obstacle::Unsettled
            | Obstacle::Output { .. } => vec![format!("Blocked      {why}.")],
            // The standing, binding and catalog lines give the specific
            // historical or interface problem.
            _ => Vec::new(),
        }
    }
}

impl Catalog<'_> {
    pub(in super::super) fn lines(&self) -> Vec<String> {
        match self {
            Self::Absent => vec![format!("Controls     {}.", Obstacle::Unmatched)],
            Self::Invalid(reason) => vec![format!("Controls     Unavailable · {reason}.")],
            Self::Changed(active) => vec![format!(
                "Current      {}. This differs from the recorded interface. Today’s cases are not assigned to this draft.",
                interface(active)
            )],
            Self::Matched(controls) => vec![
                format!(
                    "Controls     {} synthetic cases match this plan.",
                    controls.count
                ),
                format!("Challenge    {}", controls.challenge),
                format!(
                    "Needed       1 build and up to {} trials · fresh processes · separate grant.",
                    controls.count
                ),
                format!("Still open   {}", controls.collector),
            ],
        }
    }
}
