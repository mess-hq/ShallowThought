//! The public half of a control suite. A response either has this shape or is
//! refused as a whole. Shape alone never says that an answer is right.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::experiment::{escape::diagnostic, evaluate::Object};

const VERSION: u32 = 1;

/// Every check that a response must report, and the unit of each quantity.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    version: u32,
    checks: Vec<Object<Required>>,
}

impl Contract {
    pub fn check(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err("unsupported contract version".into());
        }

        if self.checks.is_empty()
            || !unique(self.checks.iter().map(|Object(c)| &c.name))
            || !self
                .checks
                .iter()
                .all(|Object(c)| unique(c.quantities.iter().map(|Object(q)| &q.name)))
        {
            return Err("the contract needs unique checks and quantities".into());
        }

        Ok(())
    }

    pub fn names(&self, check: &str) -> bool {
        self.checks.iter().any(|Object(c)| c.name == check)
    }

    /// Read exactly one response. Anything after the object refuses it.
    pub fn parse(&self, bytes: &[u8], record: &BTreeSet<String>) -> Result<Answers, String> {
        let Object(response) = serde_json::from_slice::<Object<Response>>(bytes)
            .map_err(|e| format!("the output is not one response ({})", shown(&e.to_string())))?;

        if response.version != VERSION {
            return Err("the response names another contract version".into());
        }

        self.admit(&response.checks, record)
    }

    /// The same rules admit an expected answer and an observed one.
    pub fn admit(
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u32,
    checks: Vec<Object<Check>>,
}

/// One check as written, before its references and units are admitted.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Check {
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

#[derive(Debug, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(in crate::experiment) struct Answer {
    pub state: State,
    pub observations: BTreeSet<String>,
    pub quantities: BTreeMap<String, Amount>,
}

pub(super) type Answers = BTreeMap<String, Answer>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(in crate::experiment) struct Amount {
    pub value: i64,
    pub unit: String,
}

fn unique<'a>(names: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    names.into_iter().all(|name| seen.insert(name))
}

fn shown(text: &str) -> String {
    diagnostic(text, 128)
}
