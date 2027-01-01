//! What a person reads before consent and before retiring an approval.
//! Nothing here comes from the author.

mod attempt;
mod checks;
mod disclosure;
mod draft;
mod generated;
mod usage;
mod validation;

use super::{Inputs, Preview, Record, Request, Stage};
use crate::experiment::{
    Error,
    escape::{diagnostic, printable},
    planning::{
        Settings,
        render::{quote, short},
        review::{Review, attempt::Exposure, render::requirement},
    },
    reviewed_controls::Identity,
    worker::Policy,
};

pub(in crate::experiment) use draft::Part;

const CURRENT_PLAN: &str = "Only the current revision is eligible.";

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    /// Every line comes from the terms the grant binds.
    pub fn summary(&self) -> String {
        if let Some(terms) = &self.inputs.generated {
            return self.checks_summary(terms);
        }

        let basis = &self.basis;
        let Ok(request) = self.request.authoring() else {
            return super::record::damaged().to_string();
        };
        let settings = &self.inputs.settings;
        let cost = self.costs.get(&settings.profile).copied();

        let mut lines = vec![
            format!(
                "Evaluator preparation {} for approved plan v{}",
                self.inputs.number, basis.revision
            ),
            short("Decision", &request.plan.decision),
        ];

        if let Some(change) = &self.inputs.correction {
            lines.extend([
                format!("Correction    Send the full source of draft {} and this instruction", change.number),
                format!("Submission    SHA-256 {}", change.submission_sha256),
                format!("              {}", quote(&change.instruction)),
                "This replaces eligibility immediately, even on failure. New assignment, checks and any required review must start over. A design change requires withdrawal and a revised plan.".into(),
            ]);
        }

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
            match &self.inputs.binding {
                Some(binding) => format!("Interface     {}", interface(binding)),
                None => "Interface     Generic v1. No reviewed contract matches this exact plan.".into(),
            },
            if self.inputs.correction.is_some() {
                "Withheld      No private notes, discussion, findings, unselected files, checkout or control materials added.".into()
            } else {
                "Not sent      Private notes, discussion, other agents' answers, the rest of the critique, unselected files, the checkout, control cases or answers".into()
            },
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
            requirement(basis.evaluator_review_required, self.inputs.bound_plan()).into(),
            format!("{} · input SHA-256 {}", self.inputs.grant_name(), self.inputs.stdin_sha256),
            "Usage may be billed. Billed amount unknown. No tools authorized. CLI isolation is not guaranteed.".into(),
        ]);
        lines.join("\n")
    }

    pub fn inspect(&self) -> Result<String, Error> {
        inspect(&self.inputs, &self.request)
    }
}

impl Review {
    /// What retiring this decision also retires. Admission needs a standing
    /// approval, so after the withdrawal commits this list is final.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Withdrawal discloses the work that loses eligibility"
        )
    )]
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
    fn delivery(&self) -> &'static str {
        match self.exposure() {
            Exposure::Unstarted | Exposure::Unsent => "Unsent",
            Exposure::Possible if !matches!(self.message(), Some(Ok(_))) => "Delivery possible",
            Exposure::Possible if !self.counted() => "Reply received · not counted",
            Exposure::Possible if self.draft.is_some() => "Reply received · counted draft",
            Exposure::Possible => "Reply received · no draft",
        }
    }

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
        let kind = if self.draft.is_some() && self.version < 3 {
            "Draft"
        } else {
            "Preparation"
        };

        format!("{kind} {}", self.inputs.number)
    }
}

/// The numbered history and the terminal preview use the same presentation.
/// In particular, never turn a saved string into terminal control sequences.
fn inspect(inputs: &Inputs, request: &Request) -> Result<String, Error> {
    if let Some(terms) = &inputs.generated {
        return disclosure::inspect_checks(inputs, terms, request);
    }

    let label = inputs
        .settings
        .runtime
        .live()
        .map_or("provider", |live| live.provider.info().label);
    let stdin = serde_json::to_string(request)?;
    Ok(format!(
        "Exact {label} stdin · SHA-256 {}\n{}\nResponse schema · SHA-256 {}\n{}",
        inputs.stdin_sha256,
        exact(&stdin),
        inputs.schema_sha256,
        quote(request.schema)
    ))
}

// If the display needs to escape a character, double literal backslashes
// too. Otherwise a literal escape and the character would look identical.
fn exact(stdin: &str) -> String {
    if stdin.chars().all(printable) {
        return quote(stdin);
    }

    format!(
        "Display escapes · double backslashes are literal, other escapes name Unicode characters\n{}",
        quote(&stdin.replace('\\', "\\\\"))
    )
}

fn interface(binding: &Identity) -> String {
    format!(
        "{} v{} contract and guide · {} required checks · quantities_v1",
        binding.name, binding.version, binding.checks
    )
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

pub(super) fn grouped(bytes: u64) -> String {
    let mut text = bytes.to_string();
    let mut end = text.len();

    while end > 3 {
        end -= 3;
        text.insert(end, ',');
    }

    text
}

/// Only validated Go source can reach this view. Escaping combining
/// characters here would make them indistinguishable from literal escapes.
pub(super) fn numbered_program(source: &str) -> String {
    let mut shown = crate::experiment::planning::render::numbered(source, 1);

    if !source.ends_with('\n') {
        shown.push_str("\n      [no final newline]");
    }

    shown
}
