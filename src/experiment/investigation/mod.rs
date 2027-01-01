//! A supplied implementation and a closed set of correctness probes. All
//! policy inputs travel in the plan. Only the chosen case reaches a child.

mod checks;
mod evidence;
mod history;
mod inspection;
pub(super) mod paired;
mod render;
pub(super) mod research;
pub(super) mod selection;
pub(super) mod synthesis;

#[cfg(test)]
#[path = "../../../examples/sweep-92/mod.rs"]
mod sweep_92;

pub(super) use checks::{assess_probes, repeat};
pub(super) use evidence::{Choice, Finding, Selection, Turn};
pub(super) use inspection::{costs, inspect};
pub(super) use render::report;

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::evaluate::{Case, Contract, Role, Sample};
use super::{Error, Step, plan::valid_name, unique, worker::Runtime};
use selection::Predictions;

// Keep the decision, complete observations and the portable report
// bounded independently of the legacy evaluator's larger stream limit.
const SAMPLE_LIMIT: usize = 1024;
const TEXT_LIMIT: usize = 4096;
const COUNT_LIMIT: usize = 16;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Rule {
    MinimaxV1,
}

// Campaign authors supply public rules. Runtime selection and the response
// contract are resolved independently, and cannot be set in the project.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Definition {
    question: String,
    first: String,
    rule: Rule,
    predictions: Option<Predictions>,
    research: Option<research::Public>,
}

impl Definition {
    pub fn resolve(self, runtime: Option<&Runtime>, contract: &Contract) -> Result<Spec, Error> {
        let research = self
            .research
            .map(|public| research::Policy::resolve(public, runtime))
            .transpose()?;
        let spec = Spec {
            question: self.question,
            first: self.first,
            rule: self.rule,
            predictions: self.predictions,
            research,
        };
        spec.validate(contract)?;

        // An estimate for new campaigns only. Saved evidence is judged by
        // the reply it contains.
        if spec.research.is_some() {
            research::Proposal::check_capacity(contract, &spec.first, spec.challenges())?;
        }

        Ok(spec)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Spec {
    pub question: String,
    pub first: String,
    pub rule: Rule,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "predictions"
    )]
    pub predictions: Option<Predictions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research: Option<research::Policy>,
}

impl Spec {
    pub fn format(&self) -> research::Format {
        research::Format::for_policy(self.research.as_ref())
    }

    pub fn challenges(&self) -> bool {
        self.format().challenges()
    }

    pub fn validate(&self, contract: &Contract) -> Result<(), Error> {
        let valid_count = 2..=COUNT_LIMIT;

        if self.question.trim().is_empty()
            || self.question.len() > TEXT_LIMIT
            || self.predictions.is_some() == self.research.is_some()
            || self
                .predictions
                .as_ref()
                .is_some_and(|rows| !valid_count.contains(&rows.len()))
            || !valid_count.contains(&contract.cases.len())
        {
            return Err(Error::Invalid(format!(
                "supply a question of 1–4096 bytes, 2–{COUNT_LIMIT} probes and either 2–{COUNT_LIMIT} hypotheses or research rules"
            )));
        }

        let mut probes = BTreeSet::new();
        let mut inputs = BTreeSet::new();
        let valid = contract.cases.iter().all(|case| {
            valid_name(&case.name)
                && probes.insert(&case.name)
                && bytes(&case.input).is_some_and(|b| inputs.insert(b))
                && bytes(&case.expected).is_some()
        });

        if !valid {
            return Err(Error::Invalid(format!(
                "use unique probe IDs and inputs, with input and expected byte arrays up to {SAMPLE_LIMIT} bytes"
            )));
        }

        if !probes.contains(&self.first) {
            return Err(Error::Invalid("first must name a contract probe".into()));
        }

        if let Some(policy) = &self.research {
            return policy.validate(&self.question);
        }

        if self.predictions.iter().flatten().any(|(id, row)| {
            !valid_name(id)
                || !probes.iter().copied().eq(row.keys())
                || row.values().any(|b| b.len() > SAMPLE_LIMIT)
        }) {
            return Err(Error::Invalid(format!(
                "use valid hypothesis IDs and one prediction of up to {SAMPLE_LIMIT} bytes per probe"
            )));
        }

        Ok(())
    }

    pub fn probe<'a>(
        &'a self,
        selection: Option<&'a Selection>,
        decisions: &'a [Choice],
        step: Step,
    ) -> Result<Option<&'a str>, Error> {
        let chosen = match step.round() {
            Some(0) => return Ok(Some(&self.first)),
            Some(1) if !self.challenges() => selection,
            // Each later pair tests the choice committed before it.
            Some(round) => decisions
                .iter()
                .filter_map(|d| d.selection.as_ref())
                .nth(round - 1),
            None if step == Step::Version => return Ok(None),
            None => {
                return Err(Error::Invalid(
                    "timing is unavailable for an investigation".into(),
                ));
            }
        };

        chosen
            .map(|s| Some(s.probe.as_str()))
            .ok_or_else(|| Error::Invalid("missing committed follow-up".into()))
    }
}

fn predictions<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Predictions>, D::Error> {
    unique::nested(de).map(Some)
}

fn count(n: usize, noun: &str) -> String {
    let suffix = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{suffix}")
}

pub(super) fn steps(spec: Option<&Spec>) -> Vec<Step> {
    match spec {
        Some(Spec {
            research: Some(policy),
            ..
        }) => policy.terms().steps.to_vec(),
        Some(_) => Step::INVESTIGATION.to_vec(),
        None => Step::ORDER.to_vec(),
    }
}

pub(super) fn valid_attempt_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Admission uses the wall clock across owner restarts. Monotonic elapsed
// time includes process cleanup, which may finish after the deadline.
pub(super) fn verify_schedule(
    start: u64,
    deadline: u64,
    budget: Duration,
    admissions: impl Iterator<Item = (Step, Option<u64>)>,
    research: &[research::Attempt],
) -> Result<(), Error> {
    if deadline.checked_sub(start).map(Duration::from_millis) != Some(budget) {
        return Err(Error::Invalid("inconsistent investigation deadline".into()));
    }

    let mut earliest = start;
    let mut turns = research.iter().peekable();

    for (step, admission) in admissions {
        let Some(time) = admission.filter(|t| (earliest..deadline).contains(t)) else {
            return Err(Error::Invalid(
                "invalid investigation admission time".into(),
            ));
        };
        earliest = time;

        // A director and its rival worker can follow the same pair.
        // The request's checked prefix is independently rebuilt in Review.
        while step.role() == Some(Role::Candidate)
            && let Some(attempt) = turns.next_if(|a| Some(a.request.round()) == step.round())
        {
            if !(earliest..deadline).contains(&attempt.started_unix_ms) {
                return Err(Error::Invalid("invalid research admission time".into()));
            }

            // A follow-up must wait for a committed reply. A missing
            // completion keeps every later admission outside the window.
            earliest = attempt
                .completion
                .as_ref()
                .map_or(deadline, |done| done.finished_unix_ms);
        }
    }

    if turns.next().is_some() {
        return Err(Error::Invalid("research without a parent attempt".into()));
    }

    Ok(())
}

fn bytes(sample: &Sample) -> Option<Vec<u8>> {
    let Sample::List(values) = sample else {
        return None;
    };

    if values.len() > SAMPLE_LIMIT {
        return None;
    }

    values.iter().map(|&n| u8::try_from(n).ok()).collect()
}

fn case<'a>(contract: &'a Contract, probe: &str) -> Result<&'a Case, Error> {
    contract
        .cases
        .iter()
        .find(|c| c.name == probe)
        .ok_or_else(|| Error::Invalid("unknown frozen probe".into()))
}

pub(super) fn project(contract: &Contract, probe: &str) -> Result<Contract, Error> {
    Ok(Contract {
        version: contract.version,
        baseline: contract.baseline.clone(),
        evaluator: contract.evaluator.clone(),
        cases: vec![case(contract, probe)?.clone()],
        // A v1 workload can itself refer to other cases. It has no place
        // in a single correctness probe.
        workload: serde_json::json!({}),
    })
}
