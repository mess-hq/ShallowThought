//! What a person reads before consent and before retiring an approval.
//! Nothing here comes from the author.

mod attempt;
mod checks;
mod draft;

use super::{
    Preview, Record,
    contract::{GRANT, SCHEMA},
};
use crate::experiment::{
    Error,
    escape::diagnostic,
    planning::{
        Settings,
        render::{quote, short},
        review::{Review, render::requirement},
    },
    worker::Policy,
};

pub(in crate::experiment) use draft::Part;

const CURRENT_PLAN: &str = "If viewing an earlier revision, type L first.";

impl Preview {
    /// Every line comes from the terms the grant binds.
    pub fn summary(&self) -> String {
        let basis = &self.basis;
        let request = &self.request;
        let settings = &self.inputs.settings;
        let cost = self.costs.get(&settings.profile).copied();

        let mut lines = vec![
            format!(
                "Evaluator preparation {} for approved plan v{}",
                self.inputs.number, basis.revision
            ),
            short("Decision", &request.plan.decision),
        ];

        if let Some(earlier) = &self.earlier {
            lines.push(format!("Earlier       {earlier}"));
        }

        lines.push(format!(
            "Author        {} · cost rating {}",
            author(settings),
            cost.unwrap_or_default().name()
        ));
        let check = settings.runtime.policy().and_then(Policy::disclosure);
        lines.extend(check.map(|check| format!("              {check}")));

        lines.extend([
            format!(
                "Will send     Brief, {}, approved plan v{} and {}, methodology limits, the fixed authoring contract",
                count(request.excerpts.len(), "selected excerpt"),
                basis.revision,
                count(request.corrections.len(), "correction"),
            ),
            "Not sent      Private notes, discussion, other agents' answers, the rest of the critique, unselected files, the checkout".into(),
            format!(
                "Maximum       1 model call · {} s · no experiments",
                settings.seconds
            ),
            "Returns       One Go source file as text. Nothing compiles or runs it.".into(),
            format!("Design        Plan SHA-256 {}", basis.plan_sha256),
            format!(
                "Assessment    {} · SHA-256 {}",
                basis.assessment.review, basis.assessment.sha256
            ),
            format!(
                "Approval      {} · SHA-256 {}",
                basis.decision, basis.decision_sha256
            ),
            requirement(basis.evaluator_review_required).into(),
            format!("{GRANT} · input SHA-256 {}", self.inputs.stdin_sha256),
            "Usage may be billed. Billed amount unknown. No tools authorized. CLI isolation is not guaranteed.".into(),
            "[I] Inspect exact inputs   agents · change assignments   [Enter] Cancel".into(),
        ]);
        lines.join("\n")
    }

    pub fn inspect(&self) -> Result<String, Error> {
        Ok(format!(
            "Exact {} stdin · SHA-256 {}\n{}\nResponse schema · SHA-256 {}\n{}",
            self.inputs
                .settings
                .runtime
                .live()
                .map_or("provider", |live| live.provider.info().label),
            self.inputs.stdin_sha256,
            quote(&serde_json::to_string(&self.request)?),
            self.inputs.schema_sha256,
            quote(SCHEMA)
        ))
    }
}

impl Review {
    /// What retiring this decision also retires. Admission needs a standing
    /// approval, so after the withdrawal commits this list is final.
    pub fn retired_work(&self, decision: &str) -> Option<String> {
        let mut lines: Vec<_> = self
            .preparations
            .list
            .iter()
            .filter(|r| r.basis.decision == decision)
            .map(Record::retirement)
            .collect();

        if lines.is_empty() {
            return None;
        }

        lines.insert(
            0,
            "Retire future use. Keep the record. This approval's evaluator work ends with it:"
                .into(),
        );
        lines.push(
            "Its record stays readable. It can never be used again, even if you approve this same plan again."
                .into(),
        );
        Some(lines.join("\n"))
    }
}

impl Record {
    fn retirement(&self) -> String {
        let name = self.name();
        let id = &self.inputs.id;

        if self.held() {
            return format!(
                "  {name} · {id} · unsettled\n  Its owner sends nothing more and asks a running call to stop. A prompt that may already have left cannot be recalled and may be billed."
            );
        }

        format!("  {name} · {id}")
    }

    fn name(&self) -> String {
        let kind = if self.draft.is_some() {
            "Draft"
        } else {
            "Preparation"
        };

        format!("{kind} {}", self.inputs.number)
    }
}

fn author(settings: &Settings) -> String {
    format!(
        "{} · {}",
        settings.profile,
        diagnostic(&settings.runtime.description(), 160)
    )
}

fn count(n: usize, word: &str) -> String {
    match n {
        0 => format!("no {word}s"),
        1 => format!("1 {word}"),
        _ => format!("{n} {word}s"),
    }
}
