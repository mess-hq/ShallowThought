//! Private records, with the decisive example first. A location proves a
//! value exists, never the interpretation an agent gives it.

use std::collections::{BTreeMap, BTreeSet};

use super::{Admission, Assessment, Error, History, Proposed, Record, count};
use crate::experiment::{
    controls::{Answer, State},
    escape::displayed,
    planning::{
        render::{field, quote},
        review::evaluator::{
            generated::Guide,
            record::damaged,
            validation::{Coverage, Derivation, Support},
        },
    },
};

pub(super) fn evidence(
    history: &History<'_>,
    proposal: &Proposed,
    result: &Assessment,
) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    let saved = history.validation;

    let answers = match saved.and_then(Record::admitted_review) {
        Some(Admission::Answers(records)) => Some(records),
        _ => None,
    };

    if let Some(first) = result.differences.first() {
        lines.push(format!("Private · Synthetic case · {}", first.check));
        let handle = &first.handle;
        let author = proposal
            .expected(handle)?
            .get(&first.check)
            .ok_or_else(damaged)?;
        lines.push(format!("Author           {}", description(author)));

        if let Some(other) = &first.other {
            let second = proposal
                .expected(other)?
                .get(&first.check)
                .ok_or_else(damaged)?;
            lines.push(format!(
                "Same input       {} · second author claim",
                description(second)
            ));
            lines.extend(citations(author, second, "Second claim"));
        } else if let Some(derived) = answers.and_then(|a| a.get(handle)) {
            let other = derived.answers.get(&first.check).ok_or_else(damaged)?;
            lines.push(format!("Reviewer         {}", description(other)));
            lines.extend(citations(author, other, "Reviewer"));
            lines.extend(support(proposal, handle, &first.check, derived)?);
        }

        lines.push(field(
            "Saved synthetic input",
            &proposal
                .blind
                .records
                .get(handle)
                .ok_or_else(damaged)?
                .to_string(),
        ));
        lines.push("Disagreements in priority order".into());

        for diff in &result.differences {
            let peer = diff.other.as_deref().unwrap_or("reviewer");
            lines.push(format!(
                "  {} vs {peer} · {} · {}",
                diff.handle,
                diff.check,
                diff.label()
            ));
        }
    } else {
        lines.push("Private · Synthetic controls".into());
    }

    if let Some(record) = saved {
        lines.extend(receipt(record)?);
    } else {
        lines.push("No independent review recorded at this preparation.".into());
    }

    lines.push(format!(
        "Coverage · {} · {} handles",
        count(result.distinct, "distinct input"),
        result.total
    ));

    if let Some(coverage) = &result.coverage {
        lines.extend(coverage_lines(coverage));
    }

    for (path, text) in &proposal.blind.requirements {
        lines.push(field(&format!("Approved · {path}"), text));
    }

    lines.extend(records(proposal, answers)?);
    lines.push(
        "Only synthetic inputs were considered. No real observations were collected or tested."
            .into(),
    );
    Ok(lines)
}

fn receipt(record: &Record) -> Result<Vec<String>, Error> {
    let terms = record.inputs.generated.as_ref().ok_or_else(damaged)?;
    let binding = terms.validation.as_ref().ok_or_else(damaged)?;
    let products = record.products.as_ref().ok_or_else(damaged)?;
    let mut lines = Vec::new();

    if record.admitted_review().is_none() {
        lines.push("No counted review. Any reply below is historical only.".into());
    }

    match &products.review {
        Some(Admission::Issue {
            kind,
            reference,
            reason,
        }) => {
            lines.push(field(&format!("Reviewer · {kind:?} · {reference}"), reason));
        }
        Some(Admission::Invalid(reason)) => lines.push(field("Admission refused", reason)),
        Some(Admission::Oversized) => {
            lines.push("Admission refused · reply exceeds 32 KiB.".into())
        }
        _ => {}
    }

    if !matches!(record.admitted_review(), Some(Admission::Answers(_)))
        && let Some(Ok(raw)) = record.message()
    {
        lines.push(field("Reviewer reply as received", raw));
    }

    lines.extend([
        format!(
            "Comparison rule v{} · review preparation {}",
            binding.rule, record.inputs.number
        ),
        format!(
            "Approved plan v{} · {} · methodology {}",
            record.basis.revision, record.basis.decision, record.basis.assessment.review
        ),
        format!(
            "Controls {} · attempt index {} · receipt SHA-256 {}",
            binding.control, binding.attempt, binding.receipt_sha256
        ),
        format!(
            "Suite SHA-256 {} · private mapping SHA-256 {}",
            binding.suite_sha256, binding.mapping_sha256
        ),
        format!("Blind SHA-256 {}", binding.blind_sha256),
        format!(
            "Request SHA-256 {} · schema SHA-256 {}",
            record.inputs.stdin_sha256, record.inputs.schema_sha256
        ),
        format!(
            "Grant SHA-256 {} · review receipt SHA-256 {}",
            record.grant.inputs_sha256,
            products.receipts[0].as_deref().unwrap_or("unavailable")
        ),
        format!(
            "Review runtime · {} · {}",
            record.inputs.settings.profile,
            record.inputs.settings.runtime.description()
        ),
    ]);
    Ok(lines)
}

fn coverage_lines(coverage: &Coverage) -> Vec<String> {
    let mut lines = vec![
        "Reviewer categories describe the whole input. The host checked the guide links and cited locations only.".into(),
    ];

    for (name, group) in [
        ("Check", &coverage.checks),
        ("Reference", &coverage.references),
    ] {
        for (key, value) in group {
            let links = value.links.iter().cloned().collect::<Vec<_>>().join(", ");

            let detail = if links.is_empty() {
                "collector only · still open".into()
            } else {
                format!("guide links {links} · {}", categories(value))
            };

            lines.push(format!("{name} {key} · {detail}"));
        }
    }

    for handle in &coverage.inconsistent {
        lines.push(format!(
            "{handle} · duplicate classified differently. No extra coverage."
        ));
    }

    for (duty, links) in &coverage.duties {
        lines.push(field(
            &format!("Collector · still open · {}", links.join(", ")),
            duty,
        ));
    }

    lines.push(field("Guide limits", &coverage.limits));
    lines
}

fn categories(value: &Support) -> String {
    let mut claims = Vec::new();

    for (category, handles) in &value.by_category {
        let handles = handles.iter().cloned().collect::<Vec<_>>().join(", ");
        claims.push(format!("{} {handles}", category.name()));
    }

    for gap in value.gaps() {
        claims.push(format!("no support for {}", gap.name()));
    }

    claims.join(" · ")
}

fn records(
    proposal: &Proposed,
    answers: Option<&BTreeMap<String, Derivation>>,
) -> Result<Vec<String>, Error> {
    let mut lines = Vec::new();
    let guide: Guide = serde_json::from_str(&proposal.blind.public_contract.guide)?;

    for (handle, id) in &proposal.private.mapping {
        let derived = answers.and_then(|map| map.get(handle));
        lines.push(field(
            &format!("{handle} · author case {id}"),
            &proposal
                .blind
                .records
                .get(handle)
                .ok_or_else(damaged)?
                .to_string(),
        ));

        if let Some(d) = derived {
            lines.push(format!("Reviewer category · {}", d.category.name()));
        }

        for (name, author) in proposal.expected(handle)? {
            lines.push(format!(
                "  {name} · author {} · cites {}",
                description(author),
                ids(&author.observations)
            ));

            if let Some(d) = derived {
                let other = d.answers.get(name).ok_or_else(damaged)?;
                lines.push(format!(
                    "  {name} · reviewer {} · cites {}",
                    description(other),
                    ids(&other.observations)
                ));
                let check = &guide
                    .interface
                    .checks
                    .iter()
                    .find(|c| c.0.name == *name)
                    .ok_or_else(damaged)?
                    .0;

                let meaning = match other.state {
                    State::Holds => &check.holds,
                    State::Fails => &check.fails,
                    State::Blocked => &check.blocked,
                };

                lines.push(field("  Guide meaning", meaning));
                lines.extend(support(proposal, handle, name, d)?);
            }
        }
    }

    Ok(lines)
}

fn citations(left: &Answer, right: &Answer, label: &str) -> Vec<String> {
    if left.observations == right.observations {
        return Vec::new();
    }

    vec![
        format!("Author cites      {}", ids(&left.observations)),
        format!("{label} cites    {}", ids(&right.observations)),
    ]
}

fn ids(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn description(answer: &Answer) -> String {
    let mut text = answer.state.to_string();

    for (name, amount) in &answer.quantities {
        text.push_str(&format!(
            " · {} {} ({name})",
            amount.value,
            displayed(&amount.unit)
        ));
    }

    text
}

fn support(
    proposal: &Proposed,
    handle: &str,
    name: &str,
    derived: &Derivation,
) -> Result<Vec<String>, Error> {
    let cited = derived.support.get(name).ok_or_else(damaged)?;
    let input = proposal.blind.records.get(handle).ok_or_else(damaged)?;
    let mut lines = vec![
        field(
            &format!("Reviewer interpretation · {}", cited.references.join(", ")),
            &cited.reason,
        ),
        "Host-checked values · list positions start at 1 within each field".into(),
    ];

    for location in &cited.locations {
        let loc = &location.0;
        let mut path = format!("{}.{}", loc.observation, loc.field);

        if loc.position != 0 {
            path.push_str(&format!("[{}]", loc.position));
        }

        let value = loc.resolve(input).ok_or_else(damaged)?;
        lines.push(quote(&format!("{path} = {value}")));
    }

    Ok(lines)
}
