//! Keep the first differing bytes beside each claim and its actual test.

use std::collections::BTreeMap;

use super::super::synthesis::Checkpoint;
use super::{
    Check, Failure, History, QUESTION, Settled, count, excerpt, first_difference, preview,
    resources,
};

pub(super) fn append(
    lines: &mut Vec<String>,
    history: &History<'_>,
    attempts: &[Settled<'_>],
    failure: Option<&Failure>,
    limitations: &str,
    synthesis: Option<&Checkpoint>,
) {
    let finding = history.finding;

    if preview(&finding.question, QUESTION).1 {
        lines.push(format!("\nFull question {:?}", finding.question));
    }

    if let Some(error) = failure {
        lines.push(format!(
            "\nBlocking failure \"{}\"",
            excerpt(&error.to_string(), 512)
        ));
    }

    hypotheses(lines, history);
    lines.push("\nChecks in order (hex bytes, zero-based offsets)".into());

    if !finding.largest_groups.is_empty() || history.checks.len() > 1 {
        lines.push(finding.rule.describe().into());
    }

    for check in &history.checks {
        describe(lines, check);
    }

    if finding.selection.is_none() && !finding.largest_groups.is_empty() {
        scores(lines, &finding.largest_groups, finding.survivors.len());
    }

    if !finding.unchecked.is_empty() {
        lines.push(format!(
            "\nUnchecked inputs (no verified observation): {}",
            finding.unchecked.join(", ")
        ));
    }

    resources::details(lines, attempts);

    if let Some(checkpoint) = synthesis {
        lines.push(format!("\n{}", checkpoint.audit()));
    }

    lines.push("\nLimits".into());
    lines.push(finding.scope.clone());
    lines.push(limitations.into());
    lines.push("Verification checks consistency. It cannot authenticate the source.".into());
}

fn hypotheses(lines: &mut Vec<String>, history: &History<'_>) {
    let finding = history.finding;

    if !history.hypotheses.is_empty() {
        lines.push("\nExplanations".into());
    }

    for (id, hypothesis) in &history.hypotheses {
        let tests = count(hypothesis.tests, "prediction");

        let disposition = match finding.contradicted_by.get(*id) {
            Some(probe) => format!("ruled out by {probe}"),
            None if hypothesis.tests == 0 => "untested".into(),
            None => "still fits".into(),
        };

        lines.push(format!("  {id}  {disposition} ({tests} tested)"));

        if let Some(claim) = hypothesis.claim {
            lines.push(format!("    Worker claim {claim:?}"));
        }
    }

    let proposals = finding
        .proposal
        .iter()
        .chain(finding.decisions.iter().map(|d| &d.proposal));
    for proposal in proposals {
        if !proposal.abstention.is_empty() {
            lines.push(format!("\nWorker abstention {:?}", proposal.abstention));
        }
    }
}

fn describe(lines: &mut Vec<String>, check: &Check<'_>) {
    let probe = check.probe;

    if let Some((selection, groups)) = check.selection {
        lines.push(format!("\n  {probe}  Selected after {}", selection.parent));
        scores(lines, groups, selection.predictions.len());
        lines.push(format!("    Input      {:02X?}", selection.input));
    } else {
        lines.push(format!("\n  {probe}  First check"));
    }

    if let Some(row) = check.row {
        if check.selection.is_none() {
            lines.push(format!("    Input      {:02X?}", row.input));
        }

        lines.push(format!("    Reference  {:02X?}", row.expected));
        lines.push(format!("    Candidate  {:02X?}", row.actual));

        if let Some((offset, expected, actual)) = first_difference(&row.expected, &row.actual) {
            lines.push(format!(
                "    First difference at byte offset {offset}. Expected {expected}, got {actual}."
            ));
        } else {
            lines.push("    Output matched the reference.".into());
        }

        if check.usable().is_none() {
            lines.push(format!(
                "    Input changed to {:02X?}. No predictions tested.",
                row.after
            ));
        }
    } else {
        lines.push("    No verified observation.".into());
    }

    for (id, predicted) in &check.predictions {
        let status = check.relationship(predicted);

        lines.push(format!("    {id} predicted {predicted:02X?} ({status})"));

        if let Some(row) = check.usable()
            && let Some((offset, expected, actual)) = first_difference(predicted, &row.actual)
        {
            lines.push(format!(
                "      First difference at byte offset {offset}. {id} predicted {expected}, candidate returned {actual}."
            ));
        }
    }
}

fn scores(lines: &mut Vec<String>, groups: &BTreeMap<String, usize>, total: usize) {
    for (probe, size) in groups {
        let split = if *size == total { " (no split)" } else { "" };
        lines.push(format!(
            "    Score  {probe} leaves at most {size} of {total}{split}"
        ));
    }
}
