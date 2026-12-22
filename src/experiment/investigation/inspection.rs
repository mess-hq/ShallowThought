//! Read-only views of a checked investigation. The saved report remains the
//! audit record. Both views use the same predictions, in commitment order.

mod details;
mod resources;
mod summary;

use std::collections::BTreeMap;

use super::super::bundle::Record;
use super::super::evaluate::Failure;
use super::super::verification::{excerpt, preview};
use super::Error;
use super::evidence::{Finding, Observation, Selection};
use super::research::{Attempt, Completion, Stage, difference};
use super::selection::Predictions;

// The default view fits a standard terminal, whatever its actual size.
const WIDTH: usize = 80;
const HEIGHT: usize = 24;
// One line for the question, leaving a column for an ellipsis.
const QUESTION: usize = WIDTH - 1;

struct History<'a> {
    finding: &'a Finding,
    checks: Vec<Check<'a>>,
    hypotheses: BTreeMap<&'a str, Hypothesis<'a>>,
}

impl<'a> History<'a> {
    fn new(finding: &'a Finding, supplied: Option<&'a Predictions>) -> Self {
        // Only v6 predictions predate the incident. Worker proposals are
        // claims until a later check tests their frozen selection.
        let first = Check {
            probe: &finding.first,
            row: finding.observations.first(),
            predictions: supplied
                .into_iter()
                .flatten()
                .filter_map(|(id, row)| Some((id.as_str(), row.get(&finding.first)?.as_slice())))
                .collect(),
            selection: None,
        };
        let mut hypotheses = BTreeMap::new();

        for &id in first.predictions.keys() {
            hypotheses.insert(id, Hypothesis::default());
        }

        let proposals = finding
            .proposal
            .iter()
            .chain(finding.decisions.iter().map(|d| &d.proposal));

        for item in proposals.flat_map(|p| &p.explanations) {
            hypotheses.entry(&item.id).or_default().claim = Some(&item.explanation);
        }

        let mut checks = vec![first];
        let single = finding
            .selection
            .iter()
            .map(|s| (s, &finding.largest_groups));
        let turns = finding
            .decisions
            .iter()
            .filter_map(|d| Some((d.selection.as_ref()?, &d.largest_groups)));

        for (selection, scores) in single.chain(turns) {
            checks.push(Check {
                probe: &selection.probe,
                row: finding.observations.get(checks.len()),
                predictions: selection
                    .predictions
                    .iter()
                    .map(|(id, bytes)| (id.as_str(), bytes.as_slice()))
                    .collect(),
                selection: Some((selection, scores)),
            });
        }

        let tested = checks
            .iter()
            .filter(|check| check.usable().is_some())
            .flat_map(|check| check.predictions.keys());

        for &id in tested {
            hypotheses.entry(id).or_default().tests += 1;
        }

        Self {
            finding,
            checks,
            hypotheses,
        }
    }

    fn survivors(&self) -> Vec<&str> {
        // A v6 or v7 finding can carry eligible rows even when the check
        // failed or changed its input. Don't present them as tested.
        self.finding
            .survivors
            .iter()
            .map(String::as_str)
            .filter(|id| self.hypotheses.get(id).is_some_and(|h| h.tests > 0))
            .collect()
    }
}

#[derive(Default)]
struct Hypothesis<'a> {
    claim: Option<&'a str>,
    tests: usize,
}

struct Check<'a> {
    probe: &'a str,
    row: Option<&'a Observation>,
    predictions: BTreeMap<&'a str, &'a [u8]>,
    selection: Option<(&'a Selection, &'a BTreeMap<String, usize>)>,
}

impl Check<'_> {
    fn usable(&self) -> Option<&Observation> {
        self.row.filter(|row| row.input == row.after)
    }
}

// Verification refuses a saved attempt without a completion. Settle that
// once so no view has to describe unfinished work.
struct Settled<'a> {
    stage: Stage,
    done: &'a Completion,
}

impl<'a> Settled<'a> {
    fn new(attempt: &'a Attempt) -> Result<Self, Error> {
        let done = attempt
            .completion
            .as_ref()
            .ok_or_else(|| Error::Invalid("missing research completion".into()))?;
        Ok(Self {
            stage: attempt.request.stage(),
            done,
        })
    }
}

pub(in crate::experiment) fn inspect(
    record: &Record,
    finding: &Finding,
    failure: Option<&Failure>,
    details: bool,
) -> Result<String, Error> {
    let spec = record
        .plan
        .as_ref()
        .and_then(|p| p.effective.investigation.as_ref());
    let Some((spec, evidence)) = spec.zip(record.investigation.as_ref()) else {
        return Err(Error::Invalid("missing investigation".into()));
    };
    let history = History::new(finding, spec.predictions.as_ref());
    let attempts = evidence
        .research_attempts()
        .iter()
        .map(Settled::new)
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = summary::lines(&history, record.verdict, failure, &attempts);

    if details {
        details::append(
            &mut lines,
            &history,
            &attempts,
            failure,
            &record.limitations,
        );
    } else {
        lines.push("Use --details for the checks or --verbose for the audit record.".into());
    }

    Ok(lines.join("\n"))
}

fn first_difference(expected: &[u8], actual: &[u8]) -> Option<(usize, String, String)> {
    let offset = difference(expected, actual)?;
    let byte = |bytes: &[u8]| match bytes.get(offset) {
        Some(value) => format!("{value:02X}"),
        None => "missing".to_owned(),
    };
    Some((offset, byte(expected), byte(actual)))
}

fn count(n: usize, noun: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{suffix}")
}

#[cfg(test)]
mod tests;
