//! Render verified fields only. The report is checked byte for byte on read.

use super::super::bundle::{InvestigationEvidence, Record};
use super::super::evaluate::{Contract, Failure, Verdict};
use super::super::printable;
use super::evidence::{Finding, Observation, Stop};
use super::{Rule, Spec};

impl Rule {
    fn describe(self) -> &'static str {
        match self {
            Self::MinimaxV1 => {
                "minimax-v1 minimizes the worst-case number of survivors. Ties go to the lowest probe ID."
            }
        }
    }
}

impl Spec {
    pub fn preview(&self, contract: &Contract, plan_id: &str) -> Vec<String> {
        let mut lines = vec![
            format!("Question     {:?}", self.question),
            format!("First        {}", self.first),
            "Follow-up    At most one unused probe, only if it separates survivors.".into(),
            format!("Rule         {}", self.rule.describe()),
        ];

        for case in &contract.cases {
            lines.push(format!(
                "Probe        {} input {} expected {}",
                case.name, case.input, case.expected
            ));
        }

        for (id, row) in &self.predictions {
            lines.push(format!("Hypothesis   {id} {row:?}"));
        }

        lines.push(format!("Approval     --approve-plan {plan_id}"));
        lines
    }
}

impl Stop {
    fn reason(self) -> &'static str {
        match self {
            Self::InsufficientExplanations => "No supplied explanation fits these observations.",
            Self::OneSurvivor => "Only one supplied explanation remains.",
            Self::Indistinguishable => "No unused probe separates the survivors.",
            Self::ExperimentLimit => "Both experiments ran. Several explanations still fit.",
            Self::InputMutated => {
                "Input changed during the call. This output cannot distinguish explanations."
            }
            Self::InvalidEvidence => {
                "Invalid or incomplete evidence leaves the question unresolved."
            }
            Self::DeadlineExpired => {
                "The original deadline expired. The question remains unresolved."
            }
            Self::Cancelled => "Cancelled. The question remains unresolved.",
        }
    }
}

impl Observation {
    fn describe(&self) -> String {
        let outcome = if self.input != self.after {
            "input changed"
        } else if self.expected != self.actual {
            "output differs from the reference"
        } else {
            "matches the reference"
        };

        format!(
            "Probe        {} ({outcome})\nInput        {:02X?}\nExpected     {}\nActual       {}\nAfter        {:02X?}\nEvidence     {}.stdout and {}.stdout",
            self.probe,
            self.input,
            display(&self.expected),
            display(&self.actual),
            self.after,
            self.baseline.name(),
            self.candidate.name()
        )
    }
}

impl Finding {
    pub fn summary(&self) -> String {
        format!(
            "{} on observed cases. {}",
            verdict(self.correctness),
            self.stop_reason
                .map_or("Investigation incomplete.", Stop::reason)
        )
    }

    pub fn describe(&self) -> String {
        let mut lines = vec![format!("Question     {:?}", self.question)];

        match self.observations.first() {
            Some(first) => lines.push(first.describe()),
            None => lines.push(format!(
                "First        {} (no verified observation)",
                self.first
            )),
        }

        if !self.largest_groups.is_empty() {
            self.describe_choice(&mut lines);
        }

        if let Some(second) = self.observations.get(1) {
            lines.push(format!("\n{}", second.describe()));
        }

        lines.push(String::new());

        for (id, probe) in &self.contradicted_by {
            lines.push(format!("Ruled out    {id} by {probe}"));
        }

        let survivors = match self.survivors.as_slice() {
            [] => "none".to_owned(),
            _ => self.survivors.join(", "),
        };

        if self.observations.iter().any(|row| row.input == row.after) {
            lines.push(format!("Survivors    {survivors}"));
        } else {
            lines.push(format!("Unassessed   {survivors}"));
        }

        if !self.unchecked.is_empty() {
            lines.push(format!("Unchecked    {}", self.unchecked.join(", ")));
        }

        if let [first, second] = self.observations.as_slice()
            && first.actual != first.expected
            && second.actual == second.expected
            && second.input == second.after
        {
            lines.push(format!(
                "Finding      {} matched. The mismatch on {} still rejects the candidate.",
                second.probe, first.probe
            ));
        }

        lines.push(format!("Correctness  {}", self.summary()));
        lines.push(format!("Scope        {}", self.scope));
        lines.join("\n")
    }

    fn describe_choice(&self, lines: &mut Vec<String>) {
        let survivors = self.selection.as_ref().map_or_else(
            || self.survivors.clone(),
            |s| s.predictions.keys().cloned().collect(),
        );
        lines.push(format!(
            "\nStill fit    {} after {}",
            survivors.join(", "),
            self.first
        ));
        lines.push(format!("Rule         {}", self.rule.describe()));

        for (probe, largest) in &self.largest_groups {
            let total = survivors.len();
            let skip = if *largest == total { " (no split)" } else { "" };
            lines.push(format!(
                "Probe score  {probe} leaves at most {largest} of {total}{skip}"
            ));
        }

        let Some(selection) = &self.selection else {
            return;
        };
        lines.push(format!(
            "Selected     {} {:02X?} after {}",
            selection.probe, selection.input, selection.parent
        ));

        for (id, predicted) in &selection.predictions {
            lines.push(format!("Prediction   {id}  {}", display(predicted)));
        }
    }
}

pub(in crate::experiment) fn report(
    record: &Record,
    evidence: &InvestigationEvidence,
    result: Result<&str, &Failure>,
) -> String {
    let tool = match result {
        Ok(tool) => format!("Tool         {tool:?}"),
        // This can quote the candidate's stderr. Keep it on one escaped
        // line so it cannot pass for a line of the report.
        Err(error) => format!("Failure      {:?}", error.to_string()),
    };

    format!(
        "{}\nRun          {} (deadline {} Unix ms)\nApproved plan {}\nBuild        {}\n{}\n\n{}\n\n\
         Frozen probes and expectations in contract.json\n\
         Predictions, decision, parent link and attempts in record.json\n\
         Supplied claim in submission.json, implementation in candidate\n\
         Reference in baseline, checks in evaluator and evaluate.sh\n\
         Tool and diagnostics in version.stdout and <step>.stderr\n{}\n",
        verdict(record.verdict),
        evidence.run_id,
        evidence.deadline_unix_ms,
        evidence.approved_plan_id,
        record.tho,
        tool,
        evidence.finding.describe(),
        record.limitations
    )
}

fn verdict(value: Verdict) -> &'static str {
    match value {
        Verdict::Passed => "PASSED",
        Verdict::Rejected => "REJECTED",
        Verdict::Unresolved => "UNRESOLVED",
    }
}

fn display(bytes: &[u8]) -> String {
    // Show literal printable UTF-8 beside the hex. Escaping a backslash
    // here would misrepresent the very bytes being compared.
    match std::str::from_utf8(bytes) {
        Ok(text) if text.chars().all(printable) => format!("{bytes:02X?}  {text}"),
        _ => format!("{bytes:02X?}"),
    }
}
