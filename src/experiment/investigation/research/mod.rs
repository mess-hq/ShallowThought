//! A research worker can make claims about public inputs. The owner keeps
//! the reference outputs, code, run identity and all execution authority.

mod attempt;
mod proposal;
mod request;

pub(in crate::experiment) use attempt::{Attempt, Completion, Context, Disposition, FailureKind};
pub(in crate::experiment) use proposal::{Proposal, SCHEMA};
pub(in crate::experiment) use request::Request;

use serde::{Deserialize, Serialize};

use super::{COUNT_LIMIT, Error, SAMPLE_LIMIT};
use crate::experiment::{
    bundle::digest,
    process::LIMIT,
    worker::{self, Runtime},
};

const MAX_REPLY: usize = 32 * 1024;
const MAX_REQUEST: usize = 128 * 1024;
const MAX_PROSE: usize = 1024;
const DISCLOSURE: &str = "question, public requirements and framing, first probe ID, input, expected, actual and after bytes, unused probe IDs and inputs, remaining limits, instructions and response schema";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Public {
    requirements: String,
    framing: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Policy {
    pub public: Public,
    pub runtime: Runtime,
    disclosure: String,
    request_version: u32,
    response_version: u32,
    instructions_sha256: String,
    schema_sha256: String,
    max_attempts: usize,
    max_probes: usize,
    max_request_bytes: usize,
    max_reply_bytes: usize,
    max_explanations: usize,
    max_prediction_bytes: usize,
    max_prose_bytes: usize,
}

impl Policy {
    pub(super) fn resolve(public: Public, runtime: Option<&Runtime>) -> Result<Self, Error> {
        let Some(runtime @ Runtime::Codex { .. }) = runtime.filter(|r| r.valid()) else {
            return Err(Error::Invalid(
                "research requires a Codex environment. Configure environment.toml in ~/.tho (or THO_HOME) or use --environment FILE".into(),
            ));
        };

        Ok(Self {
            public,
            runtime: runtime.clone(),
            disclosure: DISCLOSURE.into(),
            request_version: 1,
            response_version: 1,
            instructions_sha256: digest(request::INSTRUCTIONS.as_bytes()),
            schema_sha256: digest(SCHEMA.as_bytes()),
            max_attempts: 1,
            max_probes: 2,
            max_request_bytes: MAX_REQUEST,
            max_reply_bytes: MAX_REPLY,
            max_explanations: COUNT_LIMIT,
            max_prediction_bytes: SAMPLE_LIMIT,
            max_prose_bytes: MAX_PROSE,
        })
    }

    pub(super) fn validate(&self, question: &str) -> Result<(), Error> {
        let public = &self.public;

        if ![question, &public.requirements, &public.framing]
            .iter()
            .all(|text| !text.trim().is_empty() && text.len() <= 4096 && worker::reviewable(text))
        {
            return Err(Error::Invalid(
                "public question, requirements and framing each need 1–4096 visible UTF-8 bytes"
                    .into(),
            ));
        }

        if *self != Self::resolve(public.clone(), Some(&self.runtime))? {
            return Err(Error::Invalid("unsupported research controls".into()));
        }

        Ok(())
    }

    pub fn authorization(&self, plan_id: &str) -> serde_json::Value {
        serde_json::json!({
            "evaluation": format!("--approve-plan {plan_id}"),
            "research": "--allow-provider codex",
            "sends": self.disclosure,
            "controls": "read-only, ephemeral, no tools",
            "max_experiments": self.max_probes,
            "follow_up": "only after a verified output mismatch, unchanged input and separating predictions",
            "login_checked": false, "observed_model": null,
            "provider_retries": "no application retries, internal transport retries possible"
        })
    }

    pub(super) fn preview(&self) -> Vec<String> {
        let mut lines = vec![
            format!("Requirements {:?}", self.public.requirements),
            format!("Framing      {:?}", self.public.framing),
            format!("Sends        {DISCLOSURE}"),
            "Research     Only after a verified output mismatch with unchanged input.".into(),
            format!(
                "Limits       One turn, {MAX_REQUEST} request bytes, {MAX_REPLY} reply bytes, {LIMIT} bytes per stream"
            ),
            format!(
                "Response     v1 abstention or 2–{COUNT_LIMIT} explanations with citations and exact predictions up to {SAMPLE_LIMIT} bytes each"
            ),
            "Approval     --allow-provider codex with this environment (login unchecked)".into(),
        ];

        if let Some(live) = self.runtime.live() {
            lines.push(format!(
                "Worker       Codex CLI {} (declared), model {}, read-only, ephemeral, no tools or application retries",
                live.cli_version, live.model
            ));
        }

        lines
    }
}
