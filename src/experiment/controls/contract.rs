//! The public half of a control suite. A response either has this shape or is
//! refused as a whole. Shape alone never says that an answer is right.

mod derived;
mod sizing;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::experiment::{escape::diagnostic, evaluate::Object};

pub(in crate::experiment) use derived::{Derived, admit_answers};
pub(super) use sizing::compact_v1;

const VERSION: u32 = 1;

/// A host choice sealed with the controls. Neither the shape of a response
/// nor a parse failure gets to choose the dialect.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Format {
    SharedV1 { fields: Vec<String> },
    QuantitiesV1,
}

/// Every check that a response must report, and the unit of each quantity.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    version: u32,
    checks: Vec<Object<Required>>,
}

#[derive(Debug)]
pub(super) struct Contract {
    pub format: Format,
    checks: Vec<Object<Required>>,
}

impl Contract {
    pub fn read(text: &str, format: &Format) -> Result<Self, String> {
        let Object(declaration) =
            serde_json::from_str::<Object<Declaration>>(text).map_err(|error| error.to_string())?;

        if declaration.version != VERSION {
            return Err("unsupported contract version".into());
        }

        let checks = declaration.checks;

        if checks.is_empty()
            || !unique(checks.iter().map(|Object(c)| &c.name))
            || checks.iter().any(|Object(c)| {
                !unique(c.quantities.iter().map(|Object(q)| &q.name))
                    || c.quantities
                        .iter()
                        .any(|Object(q)| q.unit.trim().is_empty())
            })
        {
            return Err("the contract needs unique checks and quantities with units".into());
        }

        if let Format::SharedV1 { fields } = format
            && (!unique(fields.iter()) || checks.iter().any(|c| !c.0.quantities.is_empty()))
        {
            return Err("shared v1 requires unique fields and no quantities".into());
        }

        Ok(Self {
            format: format.clone(),
            checks,
        })
    }

    pub fn names(&self, check: &str) -> bool {
        self.checks.iter().any(|Object(c)| c.name == check)
    }

    pub fn expected(&self, text: &str, record: &BTreeSet<String>) -> Result<Answers, String> {
        let checks = match self.format {
            Format::SharedV1 { .. } => serde_json::from_str(text).map(shared),
            Format::QuantitiesV1 => serde_json::from_str(text),
        }
        .map_err(|e| e.to_string())?;

        self.admit(&checks, record)
    }

    /// Read exactly one response. Anything after the object refuses it.
    pub fn parse(
        &self,
        bytes: &[u8],
        record: &BTreeSet<String>,
        expected: &Answers,
    ) -> Result<Answers, String> {
        let invalid = |e: serde_json::Error| {
            format!("the output is not one response ({})", shown(&e.to_string()))
        };

        let checks = match self.format {
            Format::SharedV1 { .. } => {
                let Object(response) =
                    serde_json::from_slice::<Object<SharedResponse>>(bytes).map_err(invalid)?;
                shared(response.checks)
            }
            Format::QuantitiesV1 => {
                let Object(response) =
                    serde_json::from_slice::<Object<Response>>(bytes).map_err(invalid)?;

                if response.version != VERSION {
                    return Err("the response names another contract version".into());
                }

                response.checks
            }
        };

        let answers = self.admit(&checks, record)?;

        if matches!(self.format, Format::SharedV1 { .. })
            && answers.iter().any(|(name, answer)| {
                answer.observations.is_empty()
                    && !expected
                        .get(name)
                        .is_some_and(|e| e.state == State::Blocked)
            })
        {
            return Err("empty support requires an explicit blocked expectation".into());
        }

        Ok(answers)
    }

    /// The same rules admit an expected answer and an observed one.
    fn admit(
        &self,
        checks: &[Object<Check>],
        record: &BTreeSet<String>,
    ) -> Result<Answers, String> {
        let mut answers = Answers::new();

        for Object(check) in checks {
            let name = shown(&check.name);
            let Some(Object(required)) = self.checks.iter().find(|c| c.0.name == check.name) else {
                return Err(format!("{name} is not in the contract"));
            };
            let answer = check
                .answer(required, record)
                .map_err(|problem| format!("{name} {problem}"))?;

            if answers.insert(check.name.clone(), answer).is_some() {
                return Err(format!("{name} is reported more than once"));
            }
        }

        match self
            .checks
            .iter()
            .find(|c| !answers.contains_key(&c.0.name))
        {
            Some(Object(missing)) => Err(format!("{} is missing", shown(&missing.name))),
            None => Ok(answers),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Required {
    name: String,
    #[serde(default)]
    quantities: Vec<Object<Unit>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unit {
    name: String,
    unit: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u32,
    checks: Vec<Object<Check>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedResponse {
    checks: Vec<Object<SharedCheck>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedCheck {
    name: String,
    status: State,
    observations: Vec<String>,
}

/// One check as written, before its references and units are admitted.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    name: String,
    state: State,
    observations: Vec<String>,
    #[serde(default)]
    quantities: Vec<Object<Quantity>>,
}

impl Check {
    fn answer(&self, required: &Required, record: &BTreeSet<String>) -> Result<Answer, String> {
        let mut observations = BTreeSet::new();

        for id in &self.observations {
            if !record.contains(id) {
                return Err(format!(
                    "cites {}, which is not in the record",
                    diagnostic(id, 64)
                ));
            }

            if !observations.insert(id.clone()) {
                return Err(format!("cites {} more than once", diagnostic(id, 64)));
            }
        }

        if self.state != State::Blocked && observations.is_empty() {
            return Err(format!("{} without citing an observation", self.state));
        }

        Ok(Answer {
            state: self.state,
            observations,
            quantities: self.quantities(required)?,
        })
    }

    fn quantities(&self, required: &Required) -> Result<BTreeMap<String, Amount>, String> {
        let mut amounts = BTreeMap::new();

        if self.state == State::Blocked {
            return match self.quantities.first() {
                Some(Object(q)) => Err(format!("is blocked but reports {}", shown(&q.name))),
                None => Ok(amounts),
            };
        }

        for Object(q) in &self.quantities {
            let name = shown(&q.name);
            let Some(Object(unit)) = required.quantities.iter().find(|u| u.0.name == q.name) else {
                return Err(format!("reports {name}, which is not in the contract"));
            };

            if q.unit != unit.unit {
                let given = diagnostic(&q.unit, 32);
                return Err(format!("reports {name} in {given}, not {}", unit.unit));
            }

            let amount = Amount {
                value: q.value,
                unit: q.unit.clone(),
            };

            // Two values for one quantity contradict each other. Equal ones
            // still leave it unclear which the program stands by.
            if amounts.insert(q.name.clone(), amount).is_some() {
                return Err(format!("reports {name} more than once"));
            }
        }

        match required
            .quantities
            .iter()
            .find(|u| !amounts.contains_key(&u.0.name))
        {
            Some(Object(missing)) => Err(format!("{} without {}", self.state, missing.name)),
            None => Ok(amounts),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Quantity {
    name: String,
    value: i64,
    unit: String,
}

/// What a program says about one requirement.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(try_from = "String", rename_all = "snake_case")]
pub(in crate::experiment) enum State {
    Holds,
    Fails,
    Blocked,
}

// Serde also admits externally tagged unit variants such as {"holds":null}.
// Both the answer key and the response require a literal string.
impl TryFrom<String> for State {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "holds" => Ok(Self::Holds),
            "fails" => Ok(Self::Fails),
            "blocked" => Ok(Self::Blocked),
            _ => Err("unknown variant for check state"),
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Holds => "holds",
            Self::Fails => "fails",
            Self::Blocked => "blocked",
        })
    }
}

/// An admitted check. Sets and maps make the order it was written in irrelevant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Answer {
    pub state: State,
    pub observations: BTreeSet<String>,
    pub quantities: BTreeMap<String, Amount>,
}

pub(in crate::experiment) type Answers = BTreeMap<String, Answer>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Amount {
    pub value: i64,
    pub unit: String,
}

/// Let authoring use the same declaration parser without exposing answers.
pub(in crate::experiment) fn declaration_summary(
    text: &str,
    format: &Format,
) -> Result<(u32, usize), String> {
    Ok((VERSION, Contract::read(text, format)?.checks.len()))
}

/// An intentionally incomplete response. Even deleting states, citations
/// and quantities cannot save the required envelope or any of these names.
/// Fitting it is necessary but says nothing about a complete reply.
#[cfg(test)]
pub(in crate::experiment) fn stdout_floor(text: &str, format: &Format) -> Result<u64, String> {
    let contract = Contract::read(text, format)?;
    let checks: Vec<_> = contract
        .checks
        .iter()
        .map(|Object(check)| serde_json::json!({"name": check.name}))
        .collect();

    let envelope = match format {
        Format::QuantitiesV1 => serde_json::json!({"version": VERSION, "checks": checks}),
        Format::SharedV1 { .. } => serde_json::json!({"checks": checks}),
    };

    serde_json::to_vec(&envelope)
        .map(|bytes| bytes.len() as u64)
        .map_err(|error| error.to_string())
}

fn shared(checks: Vec<Object<SharedCheck>>) -> Vec<Object<Check>> {
    checks
        .into_iter()
        .map(|Object(check)| {
            Object(Check {
                name: check.name,
                state: check.status,
                observations: check.observations,
                quantities: Vec::new(),
            })
        })
        .collect()
}

fn unique<'a>(names: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    names
        .into_iter()
        .all(|name| !name.trim().is_empty() && seen.insert(name))
}

fn shown(text: &str) -> String {
    diagnostic(text, 128)
}
