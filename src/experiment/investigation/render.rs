//! Render verified fields only. The report is checked byte for byte on read.

mod turns;

use super::super::bundle::{InvestigationEvidence, Record};
use super::super::escape::printable;
use super::super::evaluate::{Contract, Failure, Verdict};
use super::evidence::{Choice, Finding, Observation, Stop};
use super::{Rule, Spec};

impl Rule {
    pub(super) fn describe(self) -> &'static str {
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
            if self.challenges() {
                "Follow-up    At most three unused probes. Each must separate competing predictions.".into()
            } else {
                "Follow-up    At most one unused probe, only if it separates survivors.".into()
            },
            format!("Rule         {}", self.rule.describe()),
        ];

        for case in &contract.cases {
            lines.push(format!(
                "Probe        {} input {} expected {}",
                case.name, case.input, case.expected
            ));
        }

        if let Some(research) = &self.research {
            lines.extend(research.preview());
        }

        for (id, row) in self.predictions.iter().flatten() {
            lines.push(format!("Hypothesis   {id} {row:?}"));
        }

        lines.push(format!("Approval     --approve-plan {plan_id}"));
        lines
    }
}

impl Stop {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::MultipleSurvivors => {
                "Several explanations fit. A challenge requires exactly one survivor."
            }
            Self::InputsExhausted => "No unused input remains.",
            Self::IncumbentSurvived => {
                "The incumbent survived the challenge. No reopening is allowed."
            }
            Self::DirectorStopped => "The director chose to stop with work available.",
            Self::ProbeLimit => "All four permitted probes were checked.",
            Self::DirectorLimit => "Both director attempts were spent.",
            Self::WorkerLimit => "Both worker attempts were spent. No further rival is allowed.",
            Self::InvalidDirection => "Invalid director reply. No further work was launched.",
            Self::DirectorFailed => "The director attempt failed. No further work was launched.",
            Self::ReopenLimit => "The policy allows one reopening. Its test is complete.",
            Self::RequestLimit => {
                "The public request exceeds the byte limit. No further worker ran."
            }
            Self::FirstMatch => "The first probe matched. No worker was needed.",
            Self::Abstained => "The worker abstained. The cause remains open.",
            Self::InvalidProposal => "The worker proposal was invalid. No follow-up ran.",
            Self::WorkerFailed => "The research worker failed. No follow-up ran.",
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
        let reason = match (self.proposal.as_ref(), self.stop_reason) {
            (_, Some(Stop::InvalidProposal)) if !self.decisions.is_empty() => {
                "The latest proposal was invalid. No further probe ran."
            }
            (_, Some(Stop::WorkerFailed)) if !self.decisions.is_empty() => {
                "The latest worker failed. No further probe ran."
            }
            (Some(_), Some(Stop::OneSurvivor)) => {
                "One worker explanation still fits the new evidence."
            }
            (Some(_), Some(Stop::InsufficientExplanations)) => {
                "The worker's explanations are insufficient. Every prediction for the follow-up failed."
            }
            (_, Some(stop)) => stop.reason(),
            (_, None) => "Investigation incomplete.",
        };

        format!("{} on observed cases. {reason}", verdict(self.correctness))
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

        if !self.decisions.is_empty() {
            return self.describe_turns(lines);
        }

        if let Some(proposal) = &self.proposal {
            if !proposal.abstention.is_empty() {
                lines.push(format!("Abstention   {:?}", proposal.abstention));
            }

            for item in &proposal.explanations {
                lines.push(format!(
                    "Worker claim {} {:?} ({} first difference at byte {})",
                    item.id,
                    item.explanation,
                    item.parent.as_deref().unwrap_or_default(),
                    item.first_difference.unwrap_or_default()
                ));
            }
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

        if self.survivors.is_empty() && self.contradicted_by.is_empty() {
            lines.push("Explanations No predictions were tested.".into());
        } else if self.proposal.is_some()
            && self
                .observations
                .get(1)
                .is_none_or(|row| row.input != row.after)
        {
            lines.push(format!("Untested     {survivors}"));
        } else if self.observations.iter().any(|row| row.input == row.after) {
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

        if self.proposal.is_some() {
            lines.push(format!(
                "\nProposed     {} after {}",
                survivors.join(", "),
                self.first
            ));
        } else {
            lines.push(format!(
                "\nStill fit    {} after {}",
                survivors.join(", "),
                self.first
            ));
        }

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

    let mut turn = String::new();

    if let Some(policy) = record.plan.as_ref().and_then(|p| p.effective.research())
        && let Some(live) = policy.runtime.live()
    {
        turn.push_str(&format!(
            "\nResearch     {} CLI {} (declared), model {} requested{}, {}",
            live.provider.info().label,
            live.cli_version,
            live.model,
            live.reported(),
            live.provider.info().controls
        ));

        for attempt in evidence.research_attempts() {
            turn.push_str(&format!("\n{}", attempt.describe()));
        }

        if evidence.research_attempts().is_empty() {
            turn.push_str("\nResearch     No worker attempt.");
        }
    }

    if let Some(checkpoint) = &evidence.synthesis {
        turn.push_str(&format!("\n{}", checkpoint.audit()));
    }

    format!(
        "{}\nRun          {} (deadline {} Unix ms)\nApproved plan {}\nBuild        {}\n{}{turn}\n\n{}\n\n\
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

pub(super) fn verdict(value: Verdict) -> &'static str {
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
