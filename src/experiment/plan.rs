//! Portable, resolved settings. Admission, recovery and replay all bind the
//! same settings to the inputs known at submission, without authoring paths.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::bundle::{Submission, digest};
use super::process::{BUDGET, LIMIT};
use super::worker::Assignment;
use super::{Error, Step, investigation};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    pub plan_id: String,
    pub effective: Effective,
    pub sources: Sources,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Effective {
    pub version: u32,
    pub project: String,
    pub campaign: String,
    pub evaluator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submission: Option<Submission>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignment: Option<Assignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub investigation: Option<investigation::Spec>,
    pub steps: Vec<Step>,
    pub max_elapsed_seconds: u64,
    pub budget_seconds: u64,
    pub output_bytes_per_stream: usize,
}

// Source bytes explain which files the operator supplied. Host paths and
// comments may be private, and neither contributes to the effective ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sources {
    pub project_sha256: String,
    pub campaign_sha256: String,
    pub evaluator_sha256: String,
    pub environment_sha256: Option<String>,
    pub environment_max_elapsed_seconds: Option<u64>,
    pub campaign_budget_seconds: Option<u64>,
}

pub(super) fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
}

impl Sources {
    pub fn ceiling(&self) -> u64 {
        self.environment_max_elapsed_seconds
            .unwrap_or(BUDGET.as_secs())
    }

    pub fn budget(&self) -> u64 {
        self.campaign_budget_seconds
            .unwrap_or_else(|| self.ceiling())
    }
}

impl Effective {
    pub fn research(&self) -> Option<&investigation::research::Policy> {
        self.investigation.as_ref()?.research.as_ref()
    }

    fn identity(&self, inputs: &BTreeMap<String, String>) -> Result<String, Error> {
        if self.assignment.is_some() {
            // The assignment survives acceptance of a particular answer.
            let mut frozen = inputs.clone();
            frozen.remove("submission.json");
            frozen.remove("candidate");
            return Ok(digest(&serde_json::to_vec(&(
                "tho.assignment.v1",
                self,
                frozen,
            ))?));
        }

        // Fixed field order and a sorted role map form the v1 encoding.
        Ok(digest(&serde_json::to_vec(&("tho.plan.v1", self, inputs))?))
    }
}

impl Plan {
    pub fn new(
        effective: Effective,
        sources: Sources,
        inputs: &BTreeMap<String, String>,
    ) -> Result<Self, Error> {
        Ok(Self {
            plan_id: effective.identity(inputs)?,
            effective,
            sources,
        })
    }

    pub fn verify(&self, inputs: &BTreeMap<String, String>) -> Result<(), Error> {
        let e = &self.effective;
        let s = &self.sources;
        let valid_digest = |hash: &String| {
            hash.len() == 64
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        };
        let proposal = match (&e.submission, &e.assignment) {
            (Some(submission), None) => {
                inputs.get("submission.json") == Some(&digest(&serde_json::to_vec(submission)?))
            }
            (None, Some(assignment)) => s.environment_sha256.is_some() && assignment.valid(),
            _ => false,
        };

        if e.version != 1
            || !valid_name(&e.project)
            || !valid_name(&e.campaign)
            || !valid_name(&e.evaluator)
            || (e.investigation.is_some() && e.assignment.is_some())
            || (e.research().is_some() && s.environment_sha256.is_none())
            || e.steps != investigation::steps(e.investigation.as_ref())
            || e.output_bytes_per_stream != LIMIT
            || !(1..=BUDGET.as_secs()).contains(&e.max_elapsed_seconds)
            || !(1..=e.max_elapsed_seconds).contains(&e.budget_seconds)
            || s.ceiling() != e.max_elapsed_seconds
            || s.budget() != e.budget_seconds
            || (s.environment_sha256.is_none() && s.environment_max_elapsed_seconds.is_some())
            || !valid_digest(&s.project_sha256)
            || !valid_digest(&s.campaign_sha256)
            || !valid_digest(&s.evaluator_sha256)
            || !s.environment_sha256.as_ref().is_none_or(valid_digest)
            || !proposal
            || self.plan_id != e.identity(inputs)?
        {
            return Err(Error::Invalid(
                "frozen plan disagrees with execution inputs or limits".into(),
            ));
        }

        Ok(())
    }
}

pub(super) fn budget(plan: Option<&Plan>) -> Duration {
    plan.map_or(BUDGET, |p| Duration::from_secs(p.effective.budget_seconds))
}
