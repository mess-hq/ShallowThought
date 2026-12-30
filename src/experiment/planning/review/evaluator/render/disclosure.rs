//! Show exactly which calls this code would authorize. Both previews and
//! numbered history render the same request bytes and provider schemas.

use super::{
    super::{generated::Terms, record::damaged},
    Error, Inputs, Preview, Request, Stage, author, diagnostic, exact, quote, requirement,
};
use crate::experiment::{
    planning::{Settings, render::field},
    worker::Policy,
};

impl Preview {
    pub(super) fn checks_summary(&self, terms: &Terms) -> String {
        if let Some(authority) = &terms.validation {
            let mut lines = vec![
                format!("Validate checks · approved plan v{} · {}", self.basis.revision, terms.stage.grant()),
                format!("Approval {} · SHA-256 {}", self.basis.decision, self.basis.decision_sha256),
                format!("Preparation {} · control receipt SHA-256 {}", self.inputs.number, authority.receipt_sha256),
                "One fresh read-only session. This reviewer derives answers for the whole suite.".into(),
                "Will send     Approved references, public declaration and guide, neutral handles and synthetic observations.".into(),
                "Withheld      Proposal identity, case labels, reasons, targets, proposed answers, source and transcripts.".into(),
                "Neutral handles cannot prevent clues in the data or guide. Shared mistakes remain possible.".into(),
            ];
            lines.extend(recipients(&self.inputs, terms));
            lines.extend([
                format!("Maximum       1 model call · {} s total from admission · no retries", self.inputs.settings.seconds),
                format!("Confirmation expires at {} Unix ms (five minutes from preview).", authority.expires_ms()),
                "Per call      192 KiB input · 64 KiB per output stream · 32 KiB accepted reply".into(),
                "Usage may be billed. Ratings do not cap cost. CLI isolation is not guaranteed.".into(),
                "No tools or experiments authorized. Source stays text. Qualification unavailable.".into(),
                requirement(self.basis.evaluator_review_required, self.inputs.bound_plan()).into(),
                "[I] Inspect exact stdin and schema   agents · change this recipient   [Enter] Cancel".into(),
            ]);
            return lines.join("\n");
        }

        let stage = terms.stage;
        let mut lines = vec![
            format!("Prepare checks · {} · approved plan v{}", stage.label(), self.basis.revision),
            format!("Preparation {} · {} · {}", self.inputs.number, self.inputs.id, stage.grant()),
            format!("Approval {} · SHA-256 {}", self.basis.decision, self.basis.decision_sha256),
            format!("Plan SHA-256 {} · assessment SHA-256 {}", self.basis.plan_sha256, self.basis.assessment.sha256),
            "Will send     Approved plan, applied corrections, brief, selected excerpts, references and methodology limits.".into(),
        ];

        if let Some(binding) = &terms.interface {
            lines.extend([
                "For drafting only · accept this exact generated contract. It has no independent validation.".into(),
                format!("Designer submission SHA-256 {}", binding.submission_sha256),
                format!("Declaration SHA-256 {} · guide SHA-256 {}", binding.declaration_sha256, binding.guide_sha256),
            ]);

            if let Some(files) = self.request.files() {
                lines.push(field(
                    "Proposed public declaration · quantities_v1",
                    &files.declaration,
                ));
                lines.push(field(
                    "Public guide · proposed by the designer",
                    &files.guide,
                ));
            }
        }

        match stage {
            Stage::Design => lines.push("Returns a data-only contract or an inability. No previous replies, drafts or controls are sent. Neither author is authorized yet.".into()),
            Stage::Both => lines.extend([
                "Separate sessions and workspaces. Neither author receives peer work or the designer's exchange.".into(),
                "Evaluator     One Go draft. Withheld inputs and proposed answers stay private.".into(),
                "Controls      Private synthetic records and proposed answers. No evaluator draft or results.".into(),
                "To decline, press Enter. Type prepare checks redesign for a separate design preview.".into(),
            ]),
            _ => lines.push("Fresh consent for the missing role only. Earlier replies stay private and are never resent.".into()),
        }

        lines.extend(recipients(&self.inputs, terms));
        let n = terms.ratings.len();

        let calls = if n == 1 {
            "1 model call"
        } else {
            "2 model calls"
        };

        lines.extend([
            format!("Maximum       {calls} · parallelism {} · {} s total · no retries", terms.parallel, self.inputs.settings.seconds),
            "Per call      192 KiB input · 64 KiB per output stream · 32 KiB accepted reply".into(),
            "Usage may be billed. Cost ratings do not set a money limit. CLI isolation is not guaranteed.".into(),
            "No tools or experiments authorized. Source stays text. Answers stay provisional.".into(),
            requirement(self.basis.evaluator_review_required, self.inputs.bound_plan()).into(),
            "[I] Inspect exact inputs and schemas   agents · change assignments   [Enter] Cancel".into(),
        ]);
        lines.join("\n")
    }
}

pub(super) fn recipients(inputs: &Inputs, terms: &Terms) -> Vec<String> {
    let first = match terms.stage {
        Stage::Design => "Contract designer",
        Stage::Both | Stage::Evaluator => "Evaluator author",
        Stage::Controls => "Control author",
        Stage::Validate => "Independent control reviewer",
    };

    let mut lines = recipient(first, &inputs.settings, terms, 0);

    if let Some(other) = inputs.settings.review_only() {
        lines.extend(recipient("Control author", &other, terms, 1));
    }

    if terms.shared_model {
        lines.push("Shared model · fresh sessions can still make correlated mistakes.".into());

        if let Some(v) = &terms.validation {
            lines.extend(
                v.overlaps
                    .iter()
                    .map(|role| format!("  Also used by {role}")),
            );
        }
    }

    lines
}

fn recipient(label: &str, settings: &Settings, terms: &Terms, index: usize) -> Vec<String> {
    let cost = terms.ratings.get(index).copied().unwrap_or_default();
    let mut lines = vec![format!(
        "{label} · {} · cost rating {}",
        author(settings),
        cost.name()
    )];
    lines.extend(
        settings
            .runtime
            .policy()
            .and_then(Policy::disclosure)
            .map(String::from),
    );
    lines
}

pub(super) fn inspect_checks(
    inputs: &Inputs,
    terms: &Terms,
    request: &Request,
) -> Result<String, Error> {
    let mut lines = recipients(inputs, terms);
    lines.push(assignment(
        request,
        &inputs.settings,
        &inputs.stdin_sha256,
        &inputs.schema_sha256,
    )?);

    if let Some(other) = &terms.second {
        let settings = inputs.settings.review_only().ok_or_else(damaged)?;
        lines.push(assignment(
            &request.clone().controls()?,
            &settings,
            &other.stdin_sha256,
            &other.schema_sha256,
        )?);
    }

    Ok(lines.join("\n"))
}

fn assignment(
    request: &Request,
    settings: &Settings,
    input: &str,
    schema: &str,
) -> Result<String, Error> {
    let label = diagnostic(&settings.runtime.description(), 160);
    Ok(format!(
        "{} · {label}\nExact stdin · SHA-256 {input}\n{}\nResponse schema · SHA-256 {schema}\n{}",
        request.role.name(),
        exact(&serde_json::to_string(request)?),
        quote(request.schema)
    ))
}
