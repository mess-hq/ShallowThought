//! Walk each decision beside the observation that tested it. Keep
//! earlier proposals visible even after a later turn rules them out.

use super::super::research::difference;
use super::{Choice, Finding, Observation, display};

impl Finding {
    pub(super) fn describe_turns(&self, mut lines: Vec<String>) -> String {
        lines.push(format!("Rule         {}", self.rule.describe()));

        let mut results = self.observations.iter().skip(1);

        for choice in &self.decisions {
            let result = choice.selection.as_ref().and_then(|_| results.next());
            choice.describe(&mut lines, result);
        }

        if !self.survivors.is_empty() {
            lines.push(format!("Consistent   {}", self.survivors.join(", ")));
        } else if self.contradicted_by.is_empty() {
            lines.push("Explanations No predictions were tested.".into());
        } else {
            lines.push("Consistent   none".into());
        }

        if !self.unchecked.is_empty() {
            lines.push(format!("Unchecked    {}", self.unchecked.join(", ")));
        }

        lines.push(format!("Correctness  {}", self.summary()));

        if let Some(stopped) = &self.incomplete {
            // The verified pairs stand without the worker that failed.
            lines.push("Research     INCOMPLETE".into());
            lines.push(format!("Stopped at   {}", stopped.stage.name()));
            lines.push(format!(
                "Reason       {}",
                stopped.reason.for_stage(stopped.stage)
            ));
            lines.push(format!("Observations {} verified", self.observations.len()));
            lines.push(
                "Replay       Available. Repeats the verified checks without a worker.".into(),
            );
        }

        lines.push(format!("Scope        {}", self.scope));
        lines.join("\n")
    }
}

impl Choice {
    fn describe(&self, lines: &mut Vec<String>, result: Option<&Observation>) {
        lines.push(format!(
            "\nDecision     {} after reply {}",
            self.stage.name(),
            self.response_id
        ));

        if let Some(id) = &self.incumbent {
            lines.push(format!("Frozen claim {id}"));
        }

        if let Some(direction) = &self.direction {
            lines.push(format!(
                "Director     Proposed {}. Reason {:?}",
                direction.action.label(),
                direction.reason
            ));
            for citation in &direction.citations {
                lines.push(format!("Cites        {}", citation.describe()));
            }
        }

        if let Some(proposal) = &self.proposal {
            for item in &proposal.explanations {
                lines.push(format!("Worker claim {} {:?}", item.id, item.explanation));
            }

            if !proposal.abstention.is_empty() {
                lines.push(format!("Abstention   {:?}", proposal.abstention));
            }
        }

        let Some(selection) = &self.selection else {
            return;
        };

        for (probe, size) in &self.largest_groups {
            lines.push(format!(
                "Probe score  {probe} leaves at most {size} of {}",
                selection.predictions.len()
            ));
        }

        lines.push(format!(
            "Selected     {} after {}",
            selection.probe, selection.parent
        ));

        for (id, prediction) in &selection.predictions {
            lines.push(format!("Prediction   {id}  {}", display(prediction)));
        }

        let Some(row) = result else {
            lines.push(format!(
                "Untested     No verified result for {}",
                selection.probe
            ));
            return;
        };
        lines.push(row.describe());

        if row.input != row.after {
            return;
        }

        for (id, prediction) in &selection.predictions {
            if let Some(offset) = difference(prediction, &row.actual) {
                lines.push(format!(
                    "Ruled out    {id} by {}. Predicted {}, observed {}. First difference at byte {offset}.",
                    row.probe,
                    display(prediction),
                    display(&row.actual)
                ));
            } else {
                lines.push(format!("Still fits   {id} on {}", row.probe));
            }
        }
    }
}
