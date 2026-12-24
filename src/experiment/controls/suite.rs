//! The withheld half of a control suite, bound to the plan that it tests.
//! Each case says in words what it guards and quotes the approved text.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};

use super::Error;
use super::contract::{Answers, Check, Contract};
use crate::experiment::{bundle::digest, evaluate::Object};

/// The exact text of one suite. Evidence carries it so that a replay needs
/// nothing else.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Suite {
    plan: Box<RawValue>,
    contract: Box<RawValue>,
    /// The prose that explains the contract to an author.
    guide_sha256: String,
    cases: Box<RawValue>,
}

impl Suite {
    pub fn new(plan: &str, contract: &str, guide: &str, cases: &str) -> Result<Self, Error> {
        Ok(Self {
            plan: serde_json::from_str(plan)?,
            contract: serde_json::from_str(contract)?,
            guide_sha256: digest(guide.as_bytes()),
            cases: serde_json::from_str(cases)?,
        })
    }

    pub fn plan_sha256(&self) -> String {
        digest(self.plan.get().as_bytes())
    }

    pub fn sha256(&self) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(self)?))
    }

    /// Refuse a control that could not test anything it claims to test.
    pub fn controls(&self) -> Result<Controls, Error> {
        let plan: Value = serde_json::from_str(self.plan.get())?;
        let Object(contract) = serde_json::from_str::<Object<Contract>>(self.contract.get())?;
        contract.check().map_err(Error::Controls)?;
        let Object(written) = serde_json::from_str::<Object<Cases>>(self.cases.get())?;
        let mut cases = BTreeMap::new();

        if written.version != 1 || written.cases.is_empty() {
            return Err(Error::Controls("expected version 1 with cases".into()));
        }

        for Object(case) in written.cases {
            let id = case.id.clone();
            let case = case
                .admit(&plan, &contract)
                .map_err(|problem| Error::Controls(format!("{id}: {problem}")))?;

            if cases.insert(id.clone(), case).is_some() {
                return Err(Error::Controls(format!("{id} appears more than once")));
            }
        }

        Ok(Controls { contract, cases })
    }
}

/// Checked controls. Their order in the file is gone.
#[derive(Debug)]
pub(in crate::experiment) struct Controls {
    pub(super) contract: Contract,
    pub(super) cases: BTreeMap<String, Case>,
}

impl Controls {
    pub fn len(&self) -> usize {
        self.cases.len()
    }
}

#[derive(Debug)]
pub(super) struct Case {
    pub reason: String,
    pub exercises: Vec<Object<Quote>>,
    pub target: String,
    /// The only bytes that a program receives.
    pub input: String,
    pub record: BTreeSet<String>,
    pub expected: Answers,
}

impl Case {
    pub fn input_sha256(&self) -> String {
        digest(self.input.as_bytes())
    }

    pub fn expected_sha256(&self) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(&self.expected)?))
    }
}

/// Approved text that a case exercises, quoted from the plan itself.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Quote {
    pub plan: String,
    pub quote: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cases {
    version: u32,
    cases: Vec<Object<Written>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    id: String,
    reason: String,
    exercises: Vec<Object<Quote>>,
    target: String,
    input: Box<RawValue>,
    expected: Vec<Object<Check>>,
}

impl Written {
    fn admit(self, plan: &Value, contract: &Contract) -> Result<Case, String> {
        if self.reason.trim().is_empty() || self.exercises.is_empty() {
            return Err("give a reason and the approved text it exercises".into());
        }

        if let Some(Object(q)) = self.exercises.iter().find(|Object(q)| {
            q.quote.is_empty() || !resolve(plan, &q.plan).is_some_and(|t| t.contains(&q.quote))
        }) {
            return Err(format!("{} does not say {:?}", q.plan, q.quote));
        }

        if !contract.names(&self.target) {
            return Err(format!("{} is not in the contract", self.target));
        }

        let input = self.input.get();
        let record = record(input)?;
        let expected = contract.admit(&self.expected, &record)?;
        Ok(Case {
            reason: self.reason,
            exercises: self.exercises,
            target: self.target,
            input: input.into(),
            record,
            expected,
        })
    }
}

// Only the identity of an observation matters here. What it measured is
// between the plan, the control author and the program.
#[derive(Deserialize)]
struct Record {
    version: u32,
    observations: Vec<Observation>,
}

#[derive(Deserialize)]
struct Observation {
    id: String,
}

fn record(input: &str) -> Result<BTreeSet<String>, String> {
    let record: Record = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let count = record.observations.len();
    let ids: BTreeSet<_> = record.observations.into_iter().map(|o| o.id).collect();

    if record.version != 1 || ids.len() != count {
        return Err("expected a version 1 record with unique observation IDs".into());
    }

    Ok(ids)
}

// `plan.comparisons[1].measure` counts from one, as every plan view does.
fn resolve<'a>(plan: &'a Value, path: &str) -> Option<&'a str> {
    let mut at = plan;

    for step in path.strip_prefix("plan.")?.split('.') {
        let (name, index) = match step.split_once('[') {
            Some((name, rest)) => (name, Some(rest.strip_suffix(']')?.parse::<usize>().ok()?)),
            None => (step, None),
        };

        at = at.get(name)?;

        if let Some(index) = index {
            at = at.get(index.checked_sub(1)?)?;
        }
    }

    at.as_str()
}
