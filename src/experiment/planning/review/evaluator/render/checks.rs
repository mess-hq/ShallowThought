//! A plan match, an exact local assignment and authority to run are
//! separate facts. No private cases or answer digests belong in this view.

use super::{
    super::{
        Action,
        assignment::{Assessment, Obstacle, PublicMatch},
    },
    CURRENT_PLAN, Part, Record, Review, diagnostic, grouped, interface,
};

const READ: &str = "This read    No grant issued · 0 builds · 0 trials · 0 model calls";

impl Review {
    pub(super) fn checks(&self, number: Option<usize>) -> String {
        let assessment = self.applicability(number);
        let Some(record) = assessment.record else {
            return format!("{}\n{READ}", self.no_record());
        };

        if record.inputs.generated.is_some() {
            // Preserve the independent review and one-role recovery advice
            // from this prefix, including after a later review has settled.
            let mut progress = self.generated_read(record, Part::Checks, number.is_some());

            if let Err(why @ Obstacle::Generated) = assessment.target {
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

        let result = self
            .preparations
            .qualifications
            .get(&n)
            .and_then(|entries| entries.last());

        if let Some(summary) = result {
            lines.push(summary.clone());
        } else {
            lines.push(format!(
                "Draft {n} · Approved plan v{} · Behavior unchecked · Qualification on hold",
                record.basis.revision
            ));
        }

        lines.extend(self.preparations.experiments.get(&n).cloned());
        lines.push(record.author_request());
        let assignment = assessment.recorded;
        let current = assessment.assigned();

        let status = if current.is_ok() {
            "Assigned"
        } else {
            "Historical"
        };

        if let Some(saved) = assignment {
            let checks = &saved.entry.checks;
            lines.push(format!(
                "{status:<13}{} synthetic cases · reviewed catalog v{} · this submission",
                checks.cases.len(),
                checks.catalog_version
            ));
        }

        if let Ok(verified) = current {
            let size = match verified.entry.reply_bytes {
                Some(bytes) => format!(
                    "Allow {} bytes of stdout per trial for compact JSON with a final newline.",
                    grouped(bytes)
                ),
                None => "Cannot establish the required stdout per trial.".into(),
            };

            lines.push(format!("Reply size   {size}"));
        }

        lines.extend(assessment.catalog.lines(assignment.is_none()));

        if result.is_none() || current.is_err() {
            lines.extend(assessment.blockers());
        }

        // A historical generic draft still lacks its original binding.
        if record.inputs.binding.is_none() {
            lines.push(format!("Gap          {}.", Obstacle::Generic));
        }

        let next = if matches!(current, Err(Obstacle::Unassigned)) {
            format!(
                "Type assign checks to bind the reviewed cases locally. Type evaluator {n} history for the recorded request and schema."
            )
        } else if current.is_ok_and(|saved| {
            saved.entry.identity.plan_content_sha256
                == crate::experiment::reviewed_controls::SWEEP.plan_sha256
        }) && result.is_none()
        {
            format!(
                "Type evaluator qualify to check Linux ARM64 availability. Type evaluator {n} history for the assignment, approval and author request."
            )
        } else if assignment.is_some() {
            format!("Type evaluator {n} history for the assignment, approval and author request.")
        } else if record.inputs.binding.is_some() {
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

    pub(super) fn assignment_history(&self, record: &Record) -> Option<String> {
        let saved = &self.preparations.assignments;
        let n = record.inputs.number;
        let Some(assigned) = saved.get(n) else {
            return saved.damaged.then(|| Obstacle::Evidence.to_string());
        };
        let checks = &assigned.entry.checks;

        let standing = match self.applicability(Some(usize::try_from(n).ok()?)).target {
            Ok(_) if self.qualification_status(n).is_some() => "Current · assignment only".into(),
            Ok(_) => "Current · qualification on hold".into(),
            Err(why @ Obstacle::Historical(_)) => why.to_string(),
            Err(why) => format!("Historical · {why}"),
        };

        Some(format!(
            "Assignment {} · policy v{} · {standing}\nMaintainer-reviewed catalog v{} · {} cases · SHA-256 {}\nAt assignment · No grant issued · 0 builds · 0 trials · 0 model calls",
            assigned.id,
            assigned.policy,
            checks.catalog_version,
            checks.cases.len(),
            checks.catalog_sha256
        ))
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
        match self.assigned() {
            Ok(v)
                if v.entry.identity.plan_content_sha256
                    == crate::experiment::reviewed_controls::SWEEP.plan_sha256 =>
            {
                vec![
                    "Runner       Requires a reviewed Linux ARM64 installation and fresh consent."
                        .into(),
                ]
            }
            Ok(_) => vec![format!("Blocked      {}.", Obstacle::Unsupported)],
            Err(why @ Obstacle::Unassigned) => vec![
                format!("Blocked      {why}."),
                format!("Runner       {}.", Obstacle::Unavailable),
            ],
            Err(
                why @ (Obstacle::Evidence
                | Obstacle::Delivery
                | Obstacle::Policy
                | Obstacle::Replaced
                | Obstacle::Unsettled),
            ) => vec![format!("Blocked      {why}.")],
            // The standing, binding and catalog lines give the specific
            // historical or interface problem.
            _ => Vec::new(),
        }
    }
}

impl PublicMatch<'_> {
    pub(in super::super) fn lines(&self, show_match: bool) -> Vec<String> {
        match self {
            Self::Absent => vec![format!("Controls     {}.", Obstacle::Unmatched)],
            Self::Invalid(reason) => vec![format!("Controls     Unavailable · {reason}.")],
            Self::Changed(active) => vec![format!(
                "Current      {}. This differs from the recorded interface. Today’s cases are not assigned to this draft.",
                interface(active)
            )],
            Self::Matched(controls) => {
                let mut lines = Vec::new();

                if show_match {
                    lines.push(format!(
                        "Controls     {} synthetic cases match this plan.",
                        controls.count
                    ));
                }

                lines.extend([
                    format!("Challenge    {}", controls.challenge),
                    format!(
                        "Needed       1 build and up to {} trials · fresh processes · separate grant.",
                        controls.count
                    ),
                    format!("Still open   {}", controls.collector),
                ]);
                lines
            }
        }
    }
}
