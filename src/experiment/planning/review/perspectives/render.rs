//! What a person sees before a round. Nothing here comes from a model.

mod results;

use super::{
    Preview, Roster,
    contract::{GRANT, SCHEMA},
};
use crate::experiment::{
    Error,
    escape::{diagnostic, displayed},
    planning::render::{field, quote},
};

impl Roster {
    pub fn prompt(&self) -> String {
        let mut lines = vec![format!(
            "Research pool · {} · up to {} at once",
            self.pool, self.limit
        )];

        for (index, agent) in self.agents.iter().enumerate() {
            let mut line = format!("[{}] {}", index + 1, self.row(index));

            if let Some(note) = &agent.note {
                line.push_str(&format!("\n    {}", displayed(note)));
            }

            if let Some(reason) = &agent.problem {
                line.push_str(&format!("\n    unavailable · {}", diagnostic(reason, 256)));
            }

            lines.push(line);
        }

        lines.push("Type numbers or names, or all. Each choice may bill one model call.".into());
        lines.push("[Enter] Cancel".into());
        lines.join("\n")
    }

    fn row(&self, index: usize) -> String {
        let width = self.agents.iter().map(|a| a.name.len()).max().unwrap_or(0);
        let agent = &self.agents[index];
        format!(
            "{:<width$}  {} · cost {}",
            agent.name,
            agent.assignment,
            agent.cost.name()
        )
    }
}

impl Preview {
    pub fn summary(&self) -> String {
        let terms = &self.inputs.terms;
        let names = terms.names();
        let n = terms.calls;
        let mut lines = vec![
            format!(
                "Perspectives {} on plan v{}",
                self.inputs.number, self.stamp.revision
            ),
            field("Question", &self.inputs.question),
            format!("Research pool · {}", terms.pool),
        ];

        for (index, agent) in self.roster.agents.iter().enumerate() {
            let mark = if names.contains(&agent.name.as_str()) {
                'x'
            } else {
                ' '
            };

            lines.push(format!("  [{mark}] {}", self.roster.row(index)));
        }

        lines.extend([
            format!(
                "{n} independent {} requested · up to {n} model {}",
                plural(n, "response"),
                plural(n, "call")
            ),
            format!(
                "{} · up to {} at once · {} seconds shared",
                terms.exposure(),
                terms.parallel,
                terms.seconds
            ),
            "Billed amount unknown. A rating is not a spending limit.".into(),
        ]);

        let mut checks: Vec<_> = terms
            .assignments
            .iter()
            .filter_map(|a| a.recipient.runtime.read_only()?.login_check)
            .collect();
        checks.dedup();
        lines.extend(checks.into_iter().map(str::to_owned));

        lines.extend([
            format!(
                "Each agent gets the same question, saved brief and {} selected excerpts in its own workspace.",
                self.request.excerpts.len()
            ),
            "Not sent · the plan, corrections, critique, earlier replies, other agents, ratings and notes.".into(),
            "Answers are hypotheses. They cannot change or approve the plan.".into(),
            "No tools authorized. CLI isolation is not guaranteed. The material can contain secrets.".into(),
            format!(
                "{GRANT} · plan SHA-256 {}\nInput SHA-256 {}",
                self.stamp.plan_sha256, self.inputs.stdin_sha256
            ),
            "[I] Inspect material   agents · change the pool   [Enter] Cancel".into(),
        ]);
        lines.join("\n")
    }

    /// The same bytes go to everyone, so show them once under every name.
    pub fn inspect(&self) -> Result<String, Error> {
        let mut lines = vec![format!(
            "Exact stdin for every selected agent · SHA-256 {}",
            self.inputs.stdin_sha256
        )];

        for assignment in &self.inputs.terms.assignments {
            let recipient = &assignment.recipient;
            lines.push(format!(
                "  {} · {}",
                recipient.profile,
                recipient.runtime.description()
            ));
        }

        lines.push(quote(&serde_json::to_string(&self.request)?));
        lines.push(format!(
            "Response schema · SHA-256 {}\n{}",
            self.inputs.schema_sha256,
            quote(SCHEMA)
        ));
        Ok(lines.join("\n"))
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        word.into()
    } else {
        format!("{word}s")
    }
}
