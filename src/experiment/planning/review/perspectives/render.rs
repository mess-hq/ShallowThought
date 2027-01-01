//! What a person sees before a round. Nothing here comes from a model.

mod results;

use super::{
    Preview, Roster,
    contract::{Basis, GRANT, Material},
    roster::Candidate,
};
use crate::experiment::{
    Error,
    escape::{diagnostic, displayed},
    planning::render::{field, quote},
};

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The disclosure must identify the recipients and changes to the pool"
    )
)]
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

        lines.push("Each selection may bill one model call.".into());
        lines.join("\n")
    }

    fn row(&self, index: usize) -> String {
        let agent = &self.agents[index];
        self.aligned(&agent.name, &agent.terms())
    }

    fn aligned(&self, name: &str, terms: &str) -> String {
        let width = self.agents.iter().map(|a| a.name.len()).max().unwrap_or(0);
        format!("{name:<width$}  {terms}")
    }

    /// Name each difference, so a person need not compare two lists.
    pub(super) fn changes(&self, now: Option<&Self>) -> String {
        let mut lines = vec![
            "The pool changed while you were choosing. Your answer was not used. No request sent."
                .to_owned(),
        ];

        let Some(now) = now else {
            lines.push("No research pool is chosen now.".into());
            return lines.join("\n");
        };

        let find = |roster: &'_ Self, name: &str| {
            let agent = roster.agents.iter().find(|a| a.name == name)?;
            let blocked = agent.problem.as_ref().map_or("", |_| " · unavailable");
            Some(format!("{}{blocked}", agent.terms()))
        };

        if self.pool != now.pool {
            lines.push(format!("  pool · {} → {}", self.pool, now.pool));
        }

        for Candidate { name, .. } in &self.agents {
            match (find(self, name), find(now, name)) {
                (Some(old), Some(new)) if old != new => {
                    lines.push(format!("  {name} · {old} → {new}"));
                }
                (_, None) => lines.push(format!("  {name} · removed")),
                _ => {}
            }
        }

        for Candidate { name, .. } in &now.agents {
            if let (None, Some(new)) = (find(self, name), find(now, name)) {
                lines.push(format!("  {name} · added · {new}"));
            }
        }

        let (before, after) = (self.shared(now), now.shared(self));

        if before != after {
            lines.push(format!(
                "  order · {} → {}",
                before.join(", "),
                after.join(", ")
            ));
        }

        if self.limit != now.limit {
            lines.push(format!("  up to {} at once → {}", self.limit, now.limit));
        }

        if lines.len() == 1 {
            lines.push(
                "The listed agents look the same. Other private settings or this draft's agent choices changed."
                    .into(),
            );
        }

        lines.join("\n")
    }

    fn shared(&self, other: &Self) -> Vec<&str> {
        self.agents
            .iter()
            .map(|a| a.name.as_str())
            .filter(|name| other.agents.iter().any(|b| b.name == *name))
            .collect()
    }
}

impl Candidate {
    fn terms(&self) -> String {
        format!("{} · cost {}", self.assignment, self.cost.name())
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    /// Every selected row comes from the assignments the grant binds.
    pub fn summary(&self) -> String {
        let terms = &self.inputs.terms;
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
            let bound = terms
                .assignments
                .iter()
                .find(|a| a.recipient.profile == agent.name);

            lines.push(match bound {
                Some(chosen) => {
                    let shown = format!(
                        "{} · cost {}",
                        chosen.recipient.runtime.description(),
                        chosen.cost.name()
                    );
                    format!("  [x] {}", self.roster.aligned(&agent.name, &shown))
                }
                None => format!("  [ ] {}", self.roster.row(index)),
            });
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
            .filter_map(|a| a.recipient.runtime.policy()?.disclosure())
            .collect();
        checks.dedup();
        lines.extend(checks.into_iter().map(str::to_owned));

        let material = self.request.material();

        lines.extend([
            match material.basis() {
                Basis::Excerpts => format!(
                    "Each agent gets the same question, saved brief and {} selected excerpts in its own workspace.",
                    self.request.excerpts.len()
                ),
                Basis::Brief => {
                    "Each agent gets the same question and saved brief in its own workspace.".into()
                }
            },
            material.describe(),
            "Not sent · the plan, corrections, critique, earlier replies, other agents, ratings and notes.".into(),
            "Answers are hypotheses. They cannot change or approve the plan.".into(),
            "No tools authorized. CLI isolation is not guaranteed. The material can contain secrets.".into(),
            format!(
                "{GRANT} · plan SHA-256 {}\nInput SHA-256 {}",
                self.stamp.plan_sha256, self.inputs.stdin_sha256
            ),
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
            quote(self.request.material().basis().schema())
        ));
        Ok(lines.join("\n"))
    }
}

impl Material<'_> {
    /// Say whose words a checked quote comes from, before and after a round.
    fn describe(self) -> String {
        match self.basis() {
            Basis::Excerpts => "Basis · selected excerpts. A hypothesis must quote them.".into(),
            Basis::Brief => {
                let fields = if self.has_context() {
                    "original question or context"
                } else {
                    "original question. It has no context"
                };

                format!(
                    "Basis · researcher-provided brief. No excerpts were selected, so a hypothesis must quote your {fields}.\n\
                     A checked quote shows what you wrote. It does not show that it is true."
                )
            }
        }
    }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        word.into()
    } else {
        format!("{word}s")
    }
}
