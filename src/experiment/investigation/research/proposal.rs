//! Decode the final message independently of the provider envelope.
//! Explanations remain inert. Only their exact predictions reach minimax.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::super::{bytes, selection::Predictions, valid_name};
use super::{COUNT_LIMIT, Error, MAX_PROSE, MAX_REPLY, Request, SAMPLE_LIMIT, worker};
use crate::experiment::evaluate::Contract;

pub(in crate::experiment) const SCHEMA: &str = include_str!("response.schema.json");

#[derive(Debug, Clone, Copy, Error, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Invalid {
    #[error("reply exceeds the byte limit")]
    Oversized,
    #[error("malformed research reply")]
    Malformed,
    #[error("expected a reasoned abstention or 2–{COUNT_LIMIT} competing explanations")]
    Alternatives,
    #[error("invalid or repeated explanation ID or invalid explanation text")]
    Explanation,
    #[error("citation does not match the first differing byte of the observation")]
    Citation,
    #[error("expected one bounded prediction per unused probe")]
    Predictions,
    #[error("redundant explanations have identical predictions")]
    Redundant,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Proposal {
    pub abstention: String,
    pub explanations: Vec<Explanation>,
}

impl Proposal {
    pub(in crate::experiment) fn read(message: &str, request: &Request) -> Result<Self, Invalid> {
        if message.len() > MAX_REPLY {
            return Err(Invalid::Oversized);
        }

        let reply: Self = serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;
        // Derived structs also accept positional arrays. Require named
        // objects at every depth after the typed decoder has checked keys.
        let original: serde_json::Value =
            serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;

        if serde_json::to_value(&reply).map_err(|_| Invalid::Malformed)? != original {
            return Err(Invalid::Malformed);
        }

        if reply.explanations.is_empty() && prose(&reply.abstention) {
            return Ok(reply);
        }

        if !reply.abstention.is_empty() || !(2..=COUNT_LIMIT).contains(&reply.explanations.len()) {
            return Err(Invalid::Alternatives);
        }

        let first = &request.first;
        let offset = first
            .expected
            .iter()
            .zip(&first.actual)
            .take_while(|(left, right)| left == right)
            .count();
        let mut ids = BTreeSet::new();
        let mut rows = BTreeSet::new();

        for item in &reply.explanations {
            let row = item.validate(request, offset)?;

            if !ids.insert(&item.id) {
                return Err(Invalid::Explanation);
            }

            if !rows.insert(row) {
                return Err(Invalid::Redundant);
            }
        }

        Ok(reply)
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
            parent: first.into(),
            first_difference: 0,
            predictions,
        };
        let needed = serde_json::to_vec(&Self {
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
    pub parent: String,
    pub first_difference: usize,
    predictions: Vec<Prediction>,
}

impl Explanation {
    fn validate(
        &self,
        request: &Request,
        offset: usize,
    ) -> Result<BTreeMap<String, Vec<u8>>, Invalid> {
        if !valid_name(&self.id) || !prose(&self.explanation) {
            return Err(Invalid::Explanation);
        }

        if self.parent != request.first.probe || self.first_difference != offset {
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

    fn row(&self) -> BTreeMap<String, Vec<u8>> {
        self.predictions
            .iter()
            .map(|prediction| (prediction.probe.clone(), prediction.output.clone()))
            .collect()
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
