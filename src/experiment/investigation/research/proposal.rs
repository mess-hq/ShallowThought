//! Decode the final message independently of the provider envelope.
//! Explanations remain inert. Only their exact predictions reach minimax.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::super::{bytes, selection::Predictions, valid_name};
use super::reply::{Invalid, decode};
use super::request::{Stage, difference};
use super::{COUNT_LIMIT, Error, MAX_PROSE, MAX_REPLY, Request, SAMPLE_LIMIT, worker};
use crate::experiment::evaluate::Contract;

pub(super) const CHALLENGE_SCHEMA: &str = include_str!("challenge.schema.json");
pub(super) const SCHEMA: &str = include_str!("response.schema.json");

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Proposal {
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    citations: Option<Vec<Citation>>,
    pub abstention: String,
    pub explanations: Vec<Explanation>,
}

impl Proposal {
    pub(in crate::experiment) fn read(message: &str, request: &Request) -> Result<Self, Invalid> {
        let reply: Self = decode(message, MAX_REPLY)?;
        reply.check_references(request)?;

        if reply.explanations.is_empty() && prose(&reply.abstention) {
            return Ok(reply);
        }

        reply.check_count(request)?;
        reply.check_rows(request)?;
        Ok(reply)
    }

    fn check_count(&self, request: &Request) -> Result<(), Invalid> {
        let count = self.explanations.len();

        if let Some(history) = &request.history
            && history.stage != Stage::Propose
        {
            let required = if history.survivor.is_some() { 1 } else { 2 };
            if !self.abstention.is_empty() || count != required {
                return Err(Invalid::RivalCount);
            }
        } else if !self.abstention.is_empty() || !(2..=COUNT_LIMIT).contains(&count) {
            return Err(Invalid::Alternatives);
        }

        Ok(())
    }

    fn check_rows(&self, request: &Request) -> Result<(), Invalid> {
        let mut ids = BTreeSet::new();
        let mut rows = BTreeSet::new();

        if let Some(history) = &request.history {
            ids.extend(history.eliminated.iter().map(|w| &w.id));

            if let Some(survivor) = &history.survivor {
                ids.insert(&survivor.id);
                rows.insert(survivor.row());
            }
        }

        for item in &self.explanations {
            let row = item.validate(request)?;

            if !ids.insert(&item.id) {
                return Err(Invalid::Explanation);
            }

            if !rows.insert(row) {
                return Err(Invalid::Redundant);
            }
        }

        Ok(())
    }

    fn check_references(&self, request: &Request) -> Result<(), Invalid> {
        match (self.parent.as_deref(), self.citations.as_deref()) {
            (None, None) if request.history.is_none() => Ok(()),
            (Some(parent), Some(citations)) => request.check_citations(parent, citations),
            _ => Err(Invalid::History),
        }
    }

    pub(in crate::experiment::investigation) fn citations(&self) -> &[Citation] {
        self.citations.as_deref().unwrap_or_default()
    }

    pub(in crate::experiment) fn predictions(&self) -> Predictions {
        self.explanations
            .iter()
            .map(|item| (item.id.clone(), item.row()))
            .collect()
    }

    // The reference outputs estimate how long a prediction will be. Two of
    // the shortest explanations must fit before an operator approves a turn.
    // Shorter predictions remain admissible, so this never judges a reply.
    pub(in crate::experiment::investigation) fn check_capacity(
        contract: &Contract,
        first: &str,
        challenge: bool,
    ) -> Result<(), Error> {
        let predictions = contract
            .cases
            .iter()
            .filter(|case| case.name != first)
            .map(|case| {
                Some(Prediction {
                    probe: case.name.clone(),
                    output: bytes(&case.expected)?,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| Error::Invalid("invalid reference output".into()))?;
        let shortest = Explanation {
            id: "a".into(),
            explanation: "a".into(),
            parent: (!challenge).then(|| first.into()),
            first_difference: (!challenge).then_some(0),
            predictions,
        };
        let needed = serde_json::to_vec(&Self {
            parent: challenge.then(|| "0".repeat(64)),
            citations: challenge.then(|| {
                vec![Citation {
                    probe: first.into(),
                    first_difference: Some(0),
                }]
            }),
            abstention: String::new(),
            explanations: vec![shortest.clone(), shortest],
        })?
        .len();

        if needed > MAX_REPLY {
            return Err(Error::Invalid(format!(
                "two explanations with predictions as long as the reference outputs need {needed} reply bytes and the limit is {MAX_REPLY}. Use fewer probes or shorter outputs"
            )));
        }

        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Explanation {
    pub id: String,
    pub explanation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_difference: Option<usize>,
    predictions: Vec<Prediction>,
}

impl Explanation {
    fn validate(&self, request: &Request) -> Result<BTreeMap<String, Vec<u8>>, Invalid> {
        if !valid_name(&self.id) || !prose(&self.explanation) {
            return Err(Invalid::Explanation);
        }

        let first = &request.first;

        let cited = if request.history.is_some() {
            self.parent.is_none() && self.first_difference.is_none()
        } else {
            self.parent.as_ref() == Some(&first.probe)
                && self.first_difference == difference(&first.expected, &first.actual)
        };

        if !cited {
            return Err(Invalid::Citation);
        }

        let row = self.row();

        if row.len() != self.predictions.len()
            || row.len() != request.unused.len()
            || request.unused.iter().any(|p| !row.contains_key(&p.probe))
            || row.values().any(|bytes| bytes.len() > SAMPLE_LIMIT)
        {
            return Err(Invalid::Predictions);
        }

        Ok(row)
    }

    pub(super) fn project(&self, unused: &[String]) -> Self {
        let mut survivor = self.clone();
        survivor.predictions.retain(|p| unused.contains(&p.probe));
        survivor
    }

    pub(in crate::experiment::investigation) fn prediction_count(&self) -> usize {
        self.predictions.len()
    }

    pub(in crate::experiment::investigation) fn row(&self) -> BTreeMap<String, Vec<u8>> {
        self.predictions
            .iter()
            .map(|prediction| (prediction.probe.clone(), prediction.output.clone()))
            .collect()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment::investigation) struct Citation {
    pub probe: String,
    pub first_difference: Option<usize>,
}

impl Citation {
    pub(in crate::experiment::investigation) fn describe(&self) -> String {
        let offset = self
            .first_difference
            .map_or("reference match".to_owned(), |n| {
                format!("first difference at byte {n}")
            });

        format!("{} ({offset})", self.probe)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Prediction {
    probe: String,
    output: Vec<u8>,
}

fn prose(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_PROSE && worker::reviewable(text)
}
