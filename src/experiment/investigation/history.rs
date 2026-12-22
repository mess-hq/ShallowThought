//! The ordered checks and the predictions actually frozen before each one.
//! Inspection and synthesis use the same attribution and usability rules.

use std::collections::BTreeMap;

use super::evidence::{Finding, Observation, Selection};
use super::selection::Predictions;

pub(super) struct History<'a> {
    pub(super) finding: &'a Finding,
    pub(super) checks: Vec<Check<'a>>,
    pub(super) hypotheses: BTreeMap<&'a str, Hypothesis<'a>>,
}

impl<'a> History<'a> {
    pub(super) fn new(finding: &'a Finding, supplied: Option<&'a Predictions>) -> Self {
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

    pub(super) fn survivors(&self) -> Vec<&str> {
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
pub(super) struct Hypothesis<'a> {
    pub(super) claim: Option<&'a str>,
    pub(super) tests: usize,
}

pub(super) struct Check<'a> {
    pub(super) probe: &'a str,
    pub(super) row: Option<&'a Observation>,
    pub(super) predictions: BTreeMap<&'a str, &'a [u8]>,
    pub(super) selection: Option<(&'a Selection, &'a BTreeMap<String, usize>)>,
}

impl Check<'_> {
    pub(super) fn usable(&self) -> Option<&Observation> {
        self.row.filter(|row| row.input == row.after)
    }

    pub(super) fn relationship(&self, predicted: &[u8]) -> &'static str {
        match self.usable() {
            None => "untested",
            Some(row) if predicted == row.actual => "matched",
            Some(_) => "contradicted",
        }
    }

    pub(super) fn observation_id(&self) -> String {
        format!("observed({})", self.probe)
    }

    pub(super) fn test_id(&self, claim: &str, predicted: &[u8]) -> String {
        format!("{}({claim},{})", self.relationship(predicted), self.probe)
    }

    pub(super) fn supports(&self, citation: &str) -> bool {
        self.usable().is_some()
            && (self.observation_id() == citation
                || self
                    .predictions
                    .iter()
                    .any(|(id, bytes)| self.test_id(id, bytes) == citation))
    }
}
