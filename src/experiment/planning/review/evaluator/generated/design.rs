//! A checked, data-only description of one investigation. Only the host
//! chooses the wire format. The prose cannot grant authority or run code.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Request, invalid_reply, name, prose};
use crate::experiment::{
    controls::{Format, declaration_summary},
    evaluate::Object,
    planning::review::evaluator::contract::{Refusal, references},
    reviewed_controls::Public,
};

const RECORD: &str = "One version 1 object with an observations array in collection order. Each row has a unique nonempty string id and only the fields listed here. Required fields must be present. An absent field is not a measured zero. Integers are signed 64-bit values.";
const RESPONSE: &str = "Write one version 1 object with a checks array. Report each declared check exactly once. Cite the in-scope observation IDs once each. For holds and fails give all declared integer quantities in the declared units. For blocked give no quantities. Missing or inconsistent evidence blocks checks that need it.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Guide {
    version: u32,
    record: String,
    response: String,
    pub interface: Design,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Design {
    kind: Kind,
    pub fields: Vec<Object<Field>>,
    checks: Vec<Object<Check>>,
    pub collector: Vec<Object<Duty>>,
    limits: String,
}

impl Design {
    pub fn render(&self, request: &Request) -> Result<Public<String>, Refusal> {
        self.validate(request)?;
        let checks: Vec<_> = self
            .checks
            .iter()
            .map(|Object(c)| json!({"name": c.name, "quantities": c.quantities}))
            .collect();
        let declaration = json!({"version": 1, "checks": checks}).to_string();
        let format = Format::QuantitiesV1;
        declaration_summary(&declaration, &format)
            .map_err(|_| invalid_reply("invalid check names, quantities or units"))?;
        let guide = serde_json::to_string_pretty(&json!({
            "version": 1, "record": RECORD, "response": RESPONSE, "interface": self,
        }))
        .map_err(|_| invalid_reply("cannot render the proposed guide"))?;
        Ok(Public {
            declaration,
            guide,
            format,
        })
    }

    fn validate(&self, request: &Request) -> Result<(), Refusal> {
        let mut fields = BTreeSet::new();

        if !(1..=32).contains(&self.fields.len())
            || self.fields.iter().any(|Object(f)| {
                !name(&f.name)
                    || f.name == "id"
                    || !fields.insert(&f.name)
                    || !unit(&f.unit)
                    || !prose(&f.description)
                    || !prose(&f.missing)
            })
        {
            return Err(invalid_reply(
                "invalid, reserved or repeated observation field, unit or missing-data rule",
            ));
        }

        if !(1..=32).contains(&self.checks.len())
            || !prose(&self.limits)
            || !(1..=32).contains(&self.collector.len())
        {
            return Err(invalid_reply(
                "expected 1–32 checks, collector duties and limits of inference",
            ));
        }

        let approved = references(&request.plan);
        let mut covered = BTreeSet::new();
        let mut names = BTreeSet::new();

        for Object(check) in &self.checks {
            if !check.valid() || !names.insert(&check.name) {
                return Err(invalid_reply(
                    "invalid or repeated check, dependency, quantity or meaning",
                ));
            }

            cover(&approved, &check.covers, &mut covered)?;
        }

        for Object(duty) in &self.collector {
            if !prose(&duty.duty) {
                return Err(invalid_reply("invalid collector duty"));
            }

            cover(&approved, &duty.covers, &mut covered)?;
        }

        if covered.len() != approved.len() {
            return Err(invalid_reply(
                "a comparison requirement or stop rule has no check or collector duty",
            ));
        }

        self.dependencies()
    }

    // Each pass must resolve at least one more check, even when an agent
    // declared its prerequisites later in the list.
    fn dependencies(&self) -> Result<(), Refusal> {
        let mut resolved = BTreeSet::new();

        while resolved.len() < self.checks.len() {
            let before = resolved.len();

            for Object(check) in &self.checks {
                if check.depends_on.iter().all(|n| resolved.contains(n)) {
                    resolved.insert(check.name.clone());
                }
            }

            if before == resolved.len() {
                return Err(invalid_reply("unknown or cyclic check dependency"));
            }
        }

        Ok(())
    }

    pub fn record(&self, input: &Value) -> Result<(), Refusal> {
        let rows = input
            .get("observations")
            .and_then(Value::as_array)
            .filter(|rows| (1..=128).contains(&rows.len()))
            .filter(|_| input.as_object().is_some_and(|o| o.len() == 2))
            .ok_or_else(|| invalid_reply("expected only version and 1–128 observations"))?;

        for row in rows {
            let row = row
                .as_object()
                .ok_or_else(|| invalid_reply("invalid observation"))?;
            let valid = row.get("id").and_then(Value::as_str).is_some_and(name)
                && row
                    .keys()
                    .all(|key| key == "id" || self.fields.iter().any(|f| f.0.name == *key))
                && self.fields.iter().all(|Object(f)| match row.get(&f.name) {
                    Some(value) => f.kind.accepts(value),
                    None => !f.required,
                });

            if !valid {
                return Err(invalid_reply(
                    "unknown, missing or mistyped observation field",
                ));
            }
        }

        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Contract,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    pub name: String,
    pub kind: Type,
    pub required: bool,
    description: String,
    unit: String,
    missing: String,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Type {
    Integer,
    Boolean,
    Text,
    Integers,
    Booleans,
    Texts,
}

impl Type {
    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Integer => value.is_i64(),
            Self::Boolean => value.is_boolean(),
            Self::Text => value
                .as_str()
                .is_some_and(|s| s.len() <= 1024 && crate::experiment::worker::reviewable(s)),
            Self::Integers => list(value, Self::Integer),
            Self::Booleans => list(value, Self::Boolean),
            Self::Texts => list(value, Self::Text),
        }
    }

    pub fn schema(self) -> Value {
        match self {
            Self::Integer => json!({"type":"integer"}),
            Self::Boolean => json!({"type":"boolean"}),
            Self::Text => json!({"type":"string"}),
            Self::Integers => json!({"type":"array","items":Self::Integer.schema()}),
            Self::Booleans => json!({"type":"array","items":Self::Boolean.schema()}),
            Self::Texts => json!({"type":"array","items":Self::Text.schema()}),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    name: String,
    depends_on: Vec<String>,
    holds: String,
    fails: String,
    blocked: String,
    citations: String,
    quantities: Vec<Object<Quantity>>,
    covers: Vec<String>,
}

impl Check {
    fn valid(&self) -> bool {
        name(&self.name)
            && self.quantities.len() <= 16
            && self
                .quantities
                .iter()
                .all(|q| name(&q.0.name) && unit(&q.0.unit))
            && self.depends_on.len() <= 32
            && self.depends_on.iter().collect::<BTreeSet<_>>().len() == self.depends_on.len()
            && [&self.holds, &self.fails, &self.blocked, &self.citations]
                .iter()
                .all(|s| prose(s))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Quantity {
    name: String,
    unit: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Duty {
    pub duty: String,
    covers: Vec<String>,
}

fn cover<'a>(
    approved: &[(String, &str)],
    paths: &'a [String],
    covered: &mut BTreeSet<&'a str>,
) -> Result<(), Refusal> {
    if paths.is_empty()
        || paths.len() > approved.len()
        || paths
            .iter()
            .any(|p| !approved.iter().any(|(path, _)| path == p))
    {
        return Err(invalid_reply(
            "a check or duty needs valid approved references",
        ));
    }

    covered.extend(paths.iter().map(String::as_str));
    Ok(())
}

fn unit(unit: &str) -> bool {
    unit.len() <= 64 && prose(unit) && !unit.contains(['\t', '\n'])
}

fn list(value: &Value, kind: Type) -> bool {
    value
        .as_array()
        .is_some_and(|values| values.len() <= 1024 && values.iter().all(|v| kind.accepts(v)))
}
