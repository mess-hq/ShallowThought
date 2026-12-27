//! Parse the original bytes, including duplicate keys. Neither this parser
//! nor its input contains an author answer, a private ID or a mapping.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};

use super::{Blind, Error, Guide, Validation, damaged, invalid, prose};
use crate::experiment::{
    controls::{Answers, Derived, State, admit_answers},
    evaluate::Object,
    execution::literal,
    planning::review::evaluator::contract::MAX_REPLY,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Admission {
    Answers(BTreeMap<String, Derivation>),
    Issue {
        kind: Issue,
        reference: String,
        reason: String,
    },
    Invalid(String),
    Oversized,
}

impl Admission {
    pub fn read(blind: &Blind, text: &str) -> Self {
        if text.len() > MAX_REPLY {
            return Self::Oversized;
        }

        Self::parse(blind, text).unwrap_or_else(Self::Invalid)
    }

    pub fn validation(&self) -> Validation {
        match self {
            Self::Answers(_) => Validation::Reviewed,
            Self::Issue {
                kind: Issue::Hint, ..
            } => Validation::Hint,
            Self::Issue {
                kind: Issue::Clarification,
                ..
            } => Validation::Clarification,
            Self::Issue {
                kind: Issue::Inability,
                ..
            } => Validation::Inability,
            Self::Invalid(_) => Validation::InvalidReply,
            Self::Oversized => Validation::Oversized,
        }
    }

    fn parse(blind: &Blind, text: &str) -> Result<Self, String> {
        let Ok(Object(Response { version: 1, answer })) = serde_json::from_str(text) else {
            return Err("Expected exactly one version 1 review object.".into());
        };

        if let Ok(Object(Notice {
            kind,
            reference,
            reason,
        })) = serde_json::from_str(answer.get())
        {
            if !concise(&reason) || !blind.requirements.contains_key(&reference) {
                return Err("A notice needs an approved reference and a concise reason.".into());
            }

            return Ok(Self::Issue {
                kind,
                reference,
                reason,
            });
        }

        let Object(Report { kind, records }) = serde_json::from_str::<Object<Report>>(answer.get())
            .map_err(|_| "Expected answers with exact fields or one review notice.")?;
        let mut results = BTreeMap::new();
        let guide: Guide = serde_json::from_str(&blind.public_contract.guide)
            .map_err(|_| "Invalid public guide.")?;

        if kind != "answers" || records.len() != blind.records.len() {
            return Err("Expected one answer for every supplied handle.".into());
        }

        for Object(entry) in records {
            let handle = entry.handle.clone();
            let input = blind.records.get(&handle).ok_or("Unknown record handle.")?;
            let result = entry.admit(input, &blind.public_contract.declaration, &guide)?;

            if results.insert(handle, result).is_some() {
                return Err("Repeated record handle.".into());
            }
        }

        Ok(Self::Answers(results))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    Hint,
    Clarification,
    Inability,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Ordinary,
    PlausibleCounterexample,
    Missing,
}

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::PlausibleCounterexample => "counterexample",
            Self::Missing => "ambiguous or missing evidence",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Derivation {
    pub category: Category,
    pub answers: Answers,
    pub support: BTreeMap<String, Support>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Support {
    pub check: String,
    pub references: Vec<String>,
    pub reason: String,
    pub locations: Vec<Object<Location>>,
}

impl Support {
    fn verify(&self, guide: &Guide, input: &Value, answers: &Answers) -> Result<(), String> {
        let check = guide
            .interface
            .checks
            .iter()
            .find(|c| c.0.name == self.check)
            .ok_or("Unknown check in support.")?;
        let cited = &answers
            .get(&self.check)
            .ok_or("Missing answer.")?
            .observations;

        if !concise(&self.reason)
            || self.references.is_empty()
            || self.references.iter().collect::<BTreeSet<_>>().len() != self.references.len()
            || self.references.iter().any(|r| !check.0.covers.contains(r))
        {
            return Err(format!(
                "{} needs a concise reason and unique approved links from covers.",
                self.check
            ));
        }

        if self.locations.is_empty()
            || self.locations.iter().any(|Object(loc)| {
                !cited.contains(&loc.observation) || loc.resolve(input).is_none()
            })
        {
            return Err(format!(
                "{} needs locations in cited rows with existing fields and positions.",
                self.check
            ));
        }

        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub observation: String,
    pub field: String,
    pub position: usize,
}

impl Location {
    pub fn resolve<'a>(&self, input: &'a Value) -> Option<&'a Value> {
        let row = input
            .get("observations")?
            .as_array()?
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(self.observation.as_str()))?;
        let value = row.get(&self.field)?;

        match self.position.checked_sub(1) {
            None => Some(value),
            Some(index) => value.as_array()?.get(index),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u32,
    answer: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notice {
    #[serde(deserialize_with = "literal")]
    kind: Issue,
    reference: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    kind: String,
    records: Vec<Object<Entry>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    handle: String,
    #[serde(deserialize_with = "literal")]
    category: Category,
    checks: Vec<Object<Derived>>,
    support: Vec<Object<Support>>,
}

impl Entry {
    fn admit(self, input: &Value, declaration: &str, guide: &Guide) -> Result<Derivation, String> {
        let ids = input["observations"]
            .as_array()
            .ok_or("Missing observations.")?
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_owned))
            .collect();
        let answers = admit_answers(declaration, self.checks, &ids)
            .map_err(|e| format!("{} · {e}", self.handle))?;
        let mut support = BTreeMap::new();

        for Object(item) in self.support {
            item.verify(guide, input, &answers)?;

            if support.insert(item.check.clone(), item).is_some() {
                return Err("Repeated support for a check.".into());
            }
        }

        if support.len() != answers.len() {
            return Err("Missing support for a check.".into());
        }

        Ok(Derivation {
            category: self.category,
            answers,
            support,
        })
    }
}

fn concise(s: &str) -> bool {
    s.len() <= 512 && prose(s)
}

// Bound even the most optimistic complete answer. Use the shortest legal
// spellings, a single location and no quantities, regardless of meaning.
// The author’s answers cannot influence whether a preview is offered.
pub(super) fn fits(blind: &Blind) -> Result<(), Error> {
    let guide: Guide = serde_json::from_str(&blind.public_contract.guide)?;
    let mut records = Vec::new();

    for (handle, input) in &blind.records {
        let rows = input["observations"].as_array().ok_or_else(damaged)?;
        // The same row ID is required in both the answer and its location.
        // Row IDs and field names are restricted to unescaped ASCII names.
        let (id, field) = rows
            .iter()
            .filter_map(|row| {
                let id = row.get("id")?.as_str()?;
                let field = row.as_object()?.keys().min_by_key(|key| key.len())?;
                Some((id, field))
            })
            .min_by_key(|(id, field)| 2 * id.len() + field.len())
            .ok_or_else(damaged)?;
        let mut checks = Vec::new();
        let mut support = Vec::new();

        for Object(c) in &guide.interface.checks {
            let path = c
                .covers
                .iter()
                .min_by_key(|s| s.len())
                .ok_or_else(damaged)?;

            // With any declared quantity, only blocked can omit its value.
            let state = if c.requires_quantities() {
                State::Blocked
            } else {
                State::Holds
            };

            checks.push(json!({"name":c.name,"state":state,"observations":[id],"quantities":[]}));
            support.push(json!({"check":c.name,"references":[path],"reason":"x",
                "locations":[{"observation":id,"field":field,"position":0}]}));
        }

        records
            .push(json!({"handle":handle,"category":"missing","checks":checks,"support":support}));
    }

    let lower = json!({"version":1,"answer":{"kind":"answers","records":records}});

    if serde_json::to_vec(&lower)?.len() > MAX_REPLY {
        return Err(invalid(
            "even a minimal complete review would exceed 32 KiB. No call authorized",
        ));
    }

    Ok(())
}
