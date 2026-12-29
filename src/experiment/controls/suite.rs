//! The withheld half of a control suite, bound to the plan that it tests.
//! Each case says in words what it guards and quotes the approved text.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};

use super::Error;
use super::contract::{Answers, Contract, Format, compact_v1};
use crate::experiment::{bundle::digest, evaluate::Object, unique};

/// The parser refuses a plan with more levels. An input gets the same bound.
const LEVELS: usize = 127;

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

    /// RawValue drops surrounding whitespace. The caller separately checks
    /// the public file pins, which also cover the final newline.
    pub fn uses(&self, declaration: &str, guide_sha256: &str) -> bool {
        self.contract.get() == declaration.trim() && self.guide_sha256 == guide_sha256
    }

    pub fn sha256(&self) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(self)?))
    }

    /// Refuse a control that could not test anything it claims to test.
    pub fn controls(&self) -> Result<Controls, Error> {
        self.for_format(&Format::QuantitiesV1)
    }

    pub(super) fn for_format(&self, format: &Format) -> Result<Controls, Error> {
        // Value keeps the last spelling of a repeated key. Check every
        // object first so quotes and observations have only one meaning.
        fields(&self.plan)?;
        let plan: Value = serde_json::from_str(self.plan.get())?;
        let contract = Contract::read(self.contract.get(), format).map_err(Error::Controls)?;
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

    pub fn reply_bytes(&self) -> Option<u64> {
        compact_v1(&self.contract, self.cases.values().map(|case| &case.record))
    }

    /// Bind each case to the exact input and canonical answer before there
    /// is a runner, dispatch order or attempt ID.
    pub fn mapping(&self) -> Result<BTreeMap<String, (String, String)>, Error> {
        self.cases
            .iter()
            .map(|(id, case)| Ok((id.clone(), (case.input_sha256(), case.expected_sha256()?))))
            .collect()
    }

    pub fn into_answers(self) -> BTreeMap<String, Answers> {
        self.cases
            .into_iter()
            .map(|(id, case)| (id, case.expected))
            .collect()
    }
}

#[derive(Debug)]
pub(super) struct Case {
    #[cfg(test)]
    pub reason: String,
    #[cfg(test)]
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
    expected: Box<RawValue>,
}

impl Written {
    fn admit(self, plan: &Value, contract: &Contract) -> Result<Case, String> {
        if self.id.is_empty() || self.reason.trim().is_empty() || self.exercises.is_empty() {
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

        let record = record(&self.input, &contract.format)?;
        let expected = contract.expected(self.expected.get(), &record)?;
        Ok(Case {
            #[cfg(test)]
            reason: self.reason,
            #[cfg(test)]
            exercises: self.exercises,
            target: self.target,
            input: self.input.get().into(),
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
    observations: Vec<Object<Observation>>,
}

#[derive(Deserialize)]
struct Observation {
    id: String,
}

#[derive(Deserialize)]
struct Fields<'a>(
    #[serde(borrow, deserialize_with = "unique::map")] BTreeMap<String, &'a RawValue>,
);

/// Return the literal names on the input and reject ambiguous keys at any
/// depth, even in the domain-specific rows the checker does not interpret.
fn fields(input: &RawValue) -> Result<BTreeSet<String>, serde_json::Error> {
    // Every level below is parsed again with all that it holds.
    if levels(input) > LEVELS {
        return Err(serde::de::Error::custom("nested too deeply"));
    }

    let Fields(top) = serde_json::from_str(input.get())?;
    let mut pending: Vec<_> = top.values().copied().collect();

    while let Some(value) = pending.pop() {
        let raw = value.get();

        if raw.starts_with('{') {
            let Fields(nested) = serde_json::from_str(raw)?;
            pending.extend(nested.into_values());
        } else if raw.starts_with('[') {
            pending.extend(serde_json::from_str::<Vec<&RawValue>>(raw)?);
        }
    }

    Ok(top.into_keys().collect())
}

/// How deep the objects and arrays go, in one pass. The parser has already
/// accepted this text, so they are balanced and only a string has escapes.
fn levels(json: &RawValue) -> usize {
    let (mut open, mut deepest) = (0, 0);
    let (mut quoted, mut escaped) = (false, false);

    for byte in json.get().bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => quoted = !quoted,
            b'{' | b'[' if !quoted => {
                open += 1;
                deepest = deepest.max(open);
            }
            b'}' | b']' if !quoted => open -= 1,
            _ => {}
        }
    }

    deepest
}

fn record(input: &RawValue, format: &Format) -> Result<BTreeSet<String>, String> {
    let present = fields(input).map_err(|e| e.to_string())?;

    if let Format::SharedV1 { fields } = format {
        if present.iter().any(|name| !fields.contains(name)) {
            return Err("input field outside the frozen description".into());
        }

        return Ok(present);
    }

    let Object(record): Object<Record> =
        serde_json::from_str(input.get()).map_err(|e| e.to_string())?;
    let count = record.observations.len();
    let ids: BTreeSet<_> = record
        .observations
        .into_iter()
        .map(|Object(o)| o.id)
        .collect();

    if record.version != 1 || ids.len() != count || ids.contains("") {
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
