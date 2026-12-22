//! A scripted worker returns only forecasts. The owner validates and selects.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{
    selection::{self, Predictions},
    unique, valid_name,
};
use super::{Cap, Error::Invalid, Result};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Turn {
    pub request: Value,
    pub response: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Reply {
    Rows(Vec<Row>),
    Abstain(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    claim: String,
    #[serde(deserialize_with = "unique::map")]
    predictions: BTreeMap<String, String>,
}

impl Row {
    fn check(self, caps: &[Cap], forecasts: &mut Predictions) -> Result<()> {
        if !valid_name(&self.id)
            || forecasts.contains_key(&self.id)
            || self.claim.trim().is_empty()
            || self.claim.len() > 1024
            || !self
                .predictions
                .keys()
                .map(String::as_str)
                .eq(caps.iter().map(|c| c.id()))
            || self
                .predictions
                .values()
                .any(|s| !matches!(s.as_str(), "P" | "L" | "B"))
        {
            return Err(Invalid("incomplete or invalid forecast"));
        }

        let row = self
            .predictions
            .into_iter()
            .map(|(k, v)| (k, v.into_bytes()))
            .collect();
        forecasts.insert(self.id, row);
        Ok(())
    }
}

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Choice {
    pub largest_groups: BTreeMap<String, usize>,
    pub selected: Option<Cap>,
}

#[derive(Default)]
pub(super) struct Forecasts {
    remaining: Predictions,
    newcomer: Option<String>,
    pub contradicted_by: BTreeMap<String, String>,
}

impl Forecasts {
    pub fn propose(&mut self, response: &str) -> Result<Choice> {
        let rows = match serde_json::from_str(response)? {
            Reply::Abstain(why) if !why.trim().is_empty() && why.len() <= 1024 => {
                return Ok(Choice::default());
            }
            Reply::Rows(rows) if (2..=3).contains(&rows.len()) => rows,
            _ => {
                return Err(Invalid(
                    "expected two or three forecasts or a reason to abstain",
                ));
            }
        };

        for row in rows {
            row.check(&[Cap::Ten, Cap::TwentyFive], &mut self.remaining)?;
        }

        let distinct: BTreeSet<_> = self.remaining.values().collect();

        if distinct.len() != self.remaining.len() {
            self.remaining.clear();
            return Ok(Choice::default());
        }

        let choice = selection::choose(&self.remaining);
        Ok(Choice {
            largest_groups: choice.largest_groups,
            selected: choice.selected.as_deref().map(Cap::parse).transpose()?,
        })
    }

    // Only the separate post-L control admits a new prediction. Prior
    // contradictions persist, and no observation is applied twice.
    pub fn challenge(&mut self, worker: &mut impl FnMut(&Value) -> Result<String>) -> Result<Turn> {
        let Some((id, survivor)) = self.remaining.first_key_value() else {
            return Err(Invalid("no incumbent"));
        };
        let prediction =
            std::str::from_utf8(&survivor["cap-25"]).map_err(|_| Invalid("invalid forecast"))?;

        if self.remaining.len() != 1 {
            return Err(Invalid("wrong challenge context"));
        }

        let request = json!({
            "witness": {"cap-10": "L"},
            "incumbent": {"id": id, "predictions": {"cap-25": prediction}},
            "unused": ["cap-25"], "blocks_left": 1, "launches_left": 26
        });
        let response = worker(&request)?;
        let row: Row = serde_json::from_str(&response)?;

        if self.contradicted_by.contains_key(&row.id)
            || row
                .predictions
                .get("cap-25")
                .is_some_and(|value| value == prediction)
        {
            return Err(Invalid("expected a fresh rival"));
        }

        self.newcomer = Some(row.id.clone());
        row.check(&[Cap::TwentyFive], &mut self.remaining)?;
        Ok(Turn { request, response })
    }

    pub fn observe(&mut self, cap: Cap, label: &str) {
        let (_, failures) = selection::classify(&self.remaining, &[(cap.id(), label.as_bytes())]);
        self.remaining.retain(|id, _| !failures.contains_key(id));
        self.contradicted_by.extend(failures);
    }

    pub fn survivors(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.remaining.keys().cloned().collect();
        // Keep the incumbent before the later rival if neither was refuted.
        ids.sort_by_key(|id| self.newcomer.as_ref() == Some(id));
        ids
    }
}
