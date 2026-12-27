//! Routine status is host wording and counts. Only the explicit validation
//! view joins the saved answers to private cases and quotes reviewer prose.

mod detail;

use super::{
    super::{
        Action, Error, History,
        generated::Proposed,
        validation::{Admission, Assessment, Decision, overlaps},
    },
    Part, Record, Review, Stage, count,
};

impl Review {
    pub(super) fn validation_read(
        &self,
        record: &Record,
        history: &History<'_>,
        prefix: &[Record],
        part: Part,
        mut lines: Vec<String>,
    ) -> Result<String, Error> {
        let proposal = history.proposal(self)?;
        let assessment = Assessment::derive(history, &proposal)?;
        let historical = record.basis.loss(self).is_some() || !lines.is_empty();

        if historical {
            lines.push(self.approval_standing(record));
        }

        if !self.offline
            && history
                .validation
                .is_some_and(|r| r.held() && r.stop.is_none())
        {
            lines.push("Independent control review in progress · Qualification unavailable".into());
        } else {
            lines.extend(consequence(&assessment));
        }

        let pending = assessment.decision == Decision::Pending;

        if part == Part::Validation {
            lines.extend(detail::evidence(history, &proposal, &assessment)?);
        }

        if !historical {
            lines.push(self.approval_standing(record));
        }

        if let Some(saved) = history.validation {
            lines.extend(risk(prefix, saved));

            if part == Part::Validation || assessment.decision == Decision::Incomplete {
                lines.extend(saved.assignments(self, part == Part::Validation));
            }

            if saved.inputs.id != record.inputs.id && !record.counted() {
                lines.extend(record.assignments(self, false));
            }
        }

        lines.extend(self.progress(record, history, prefix, pending));
        let next = self.validation_next(record, assessment.decision);
        lines.push(format!("Next              {next}"));
        Ok(lines.join("\n"))
    }

    fn validation_next(&self, record: &Record, decision: Decision) -> &'static str {
        if self
            .preparation(None)
            .is_none_or(|last| last.inputs.id != record.inputs.id)
            || record.blocks(self.offline)
            || record.basis.loss(self).is_some()
        {
            return self.checks_next(record);
        }

        if decision.can_request() {
            if self.validation_action().is_err() {
                return "Type validate checks to inspect the blocker. No call without a fresh code.";
            }

            if matches!(
                self.checks_action(false),
                Ok(Action::Preview(Stage::Evaluator))
            ) {
                return "Type validate checks to preview an independent review. Type prepare checks to preview only the missing evaluator author.";
            }

            return if decision == Decision::Incomplete {
                "Type evaluator validation for details. Type validate checks to preview a fresh one-call review."
            } else {
                "Type validate checks to preview one independent review call."
            };
        }

        match decision {
            Decision::Clarification => {
                "Type evaluator validation to inspect the question about intent. Withdraw and revise the plan if requirements change."
            }
            Decision::Corroborated
                if matches!(
                    self.checks_action(false),
                    Ok(Action::Preview(Stage::Evaluator))
                ) =>
            {
                "Type prepare checks to preview only the missing evaluator author. Type evaluator validation to inspect the evidence."
            }
            _ => "Type evaluator validation to inspect the evidence privately.",
        }
    }
}

fn consequence(result: &Assessment) -> Vec<String> {
    let n = result.total;
    let agreed = n - result.disputed;

    let mut lines = match result.decision {
        Decision::Pending => return Vec::new(),
        Decision::Contradiction => vec![
            "Controls on hold · contradictory claims for identical inputs · 0 review calls".into(),
        ],
        Decision::Disputed => vec![format!(
            "Controls on hold · {agreed} of {n} cases agree · {} disputed",
            result.disputed
        )],
        Decision::Sparse => vec![format!(
            "Controls on hold · all {n} cases agree · insufficient coverage"
        )],
        Decision::Corroborated => vec![
            format!("Corroborated for these cases · {n} of {n} cases agree"),
            "Shared mistakes remain possible. These proposals are not a trusted answer key.".into(),
        ],
        Decision::Hint => {
            vec!["Controls on hold · reported answer hint puts independence in doubt.".into()]
        }
        Decision::Clarification => {
            vec!["Needs clarification · check the research intent or a conflicting rule.".into()]
        }
        Decision::Incomplete => {
            vec!["Incomplete · no timely, usable independent answer for this suite.".into()]
        }
    };

    if let Some(first) = result.differences.first() {
        lines.push(format!(
            "The answers disagree on {} · {}.",
            first.check,
            first.label()
        ));
    }

    if let Some(gap) = result.coverage.as_ref().and_then(|c| c.first_gap()) {
        lines.push(gap);
    }

    lines.push("Evaluator behavior unchecked · Qualification unavailable".into());
    lines
}

fn risk(prefix: &[Record], review: &Record) -> Vec<String> {
    let Some(recipient) = review.inputs.settings.runtime.live() else {
        return Vec::new();
    };
    let roles = overlaps(prefix, &review.basis, recipient.model);

    if roles.is_empty() {
        return Vec::new();
    }

    vec![format!(
        "Shared model · correlated mistakes possible · {}",
        roles.join(", ")
    )]
}

pub(super) fn work(prefix: &[Record], selected: &Record) -> String {
    let mut authors = 0;
    let mut reviews = None;

    for record in prefix.iter().filter(|r| r.basis == selected.basis) {
        if record.inputs.stage() == Some(Stage::Validate) {
            *reviews.get_or_insert(0) += record.billed();
        } else {
            authors += record.billed();
        }
    }

    let mut work = count(authors, "authoring call");

    if let Some(n) = reviews {
        work.push_str(&format!(" · {}", count(n, "review call")));
    }

    work
}
