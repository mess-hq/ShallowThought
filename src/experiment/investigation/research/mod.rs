//! A research worker can make claims about public inputs. The owner keeps
//! the reference outputs, code, run identity and all execution authority.

mod attempt;
mod proposal;
mod request;

pub(in crate::experiment) use attempt::{Attempt, Completion, Context, Disposition, FailureKind};
pub(in crate::experiment) use proposal::Proposal;
pub(super) use request::difference;
pub(in crate::experiment) use request::{Request, Stage};

use serde::{Deserialize, Serialize};

use super::{COUNT_LIMIT, Error, SAMPLE_LIMIT};
use crate::experiment::{
    bundle::digest,
    evaluate::Evaluation,
    process::LIMIT,
    worker::{self, Runtime},
};

pub(in crate::experiment) const MAX_TURNS: usize = Evaluation::PROBES.len() - 1;
const MAX_REPLY: usize = 32 * 1024;
const MAX_REQUEST: usize = 128 * 1024;
const MAX_PROSE: usize = 1024;
const DISCLOSURE: &str = "question, public requirements and framing, first probe ID, input, expected, actual and after bytes, unused probe IDs and inputs, remaining limits, instructions and response schema";

const CHALLENGE_DISCLOSURE: &str = "question, public requirements and framing, verified observations including matches, unused probe IDs and inputs, surviving claim and predictions, eliminated IDs with contradiction witnesses, remaining limits, instructions and response schema";
const CONDITIONS: &str = "Propose after a verified mismatch with unchanged input. Challenge only a sole survivor of the first follow-up. Stop if it survives. If contradicted, reopen once with one rival or two new explanations if both failed. Each fresh worker may abstain. Test only a separating unused input. Stop after the reopened test or when inputs run out.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    ChallengeV1,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Public {
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<Mode>,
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
                "research requires a Codex operator selection with --environment FILE".into(),
            ));
        };

        let challenge = public.policy.is_some();

        let (disclosure, version, instructions, schema, max_attempts, max_probes) = if challenge {
            (
                CHALLENGE_DISCLOSURE,
                2,
                request::CHALLENGE_INSTRUCTIONS,
                proposal::CHALLENGE_SCHEMA,
                MAX_TURNS,
                MAX_TURNS + 1,
            )
        } else {
            (DISCLOSURE, 1, request::INSTRUCTIONS, proposal::SCHEMA, 1, 2)
        };

        Ok(Self {
            public,
            runtime: runtime.clone(),
            disclosure: disclosure.into(),
            request_version: version,
            response_version: version,
            instructions_sha256: digest(instructions.as_bytes()),
            schema_sha256: digest(schema.as_bytes()),
            max_attempts,
            max_probes,
            max_request_bytes: MAX_REQUEST,
            max_reply_bytes: MAX_REPLY,
            max_explanations: COUNT_LIMIT,
            max_prediction_bytes: SAMPLE_LIMIT,
            max_prose_bytes: MAX_PROSE,
        })
    }

    pub fn challenges(&self) -> bool {
        self.public.policy.is_some()
    }

    pub fn schema(&self) -> &'static str {
        if self.challenges() {
            proposal::CHALLENGE_SCHEMA
        } else {
            proposal::SCHEMA
        }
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
        let mut summary = serde_json::json!({
            "evaluation": format!("--approve-plan {plan_id}"),
            "research": "--allow-provider codex --environment FILE",
            "sends": self.disclosure,
            "controls": "read-only, ephemeral, no tools",
            "max_experiments": self.max_probes,
            "follow_up": "only after a verified output mismatch, unchanged input and separating predictions",
            "login_checked": false, "observed_model": null,
            "provider_retries": "no application retries, internal transport retries possible"
        });

        if self.challenges() {
            summary["follow_up"] = CONDITIONS.into();
            summary["max_worker_attempts"] = self.max_attempts.into();
            summary["cost"] = "unknown, no billing cap".into();
            summary["deadline"] = "one original deadline including downtime".into();
        }

        summary
    }

    pub(super) fn preview(&self) -> Vec<String> {
        let (conditions, attempts, phase) = if self.challenges() {
            (
                format!("challenge-v1. {CONDITIONS}"),
                format!("At most {} sequential turns", self.max_attempts),
                "initial ",
            )
        } else {
            (
                "Only after a verified output mismatch with unchanged input.".into(),
                "One turn".into(),
                "",
            )
        };

        let mut lines = vec![
            format!("Requirements {:?}", self.public.requirements),
            format!("Framing      {:?}", self.public.framing),
            format!("Sends        {}", self.disclosure),
            format!("Research     {conditions}"),
            format!(
                "Limits       {attempts}, {MAX_REQUEST} request bytes, {MAX_REPLY} reply bytes, {LIMIT} bytes per stream"
            ),
            format!(
                "Response     v{} abstention or 2–{COUNT_LIMIT} {phase}explanations with citations and exact predictions up to {SAMPLE_LIMIT} bytes each",
                self.response_version
            ),
            "Approval     --allow-provider codex --environment FILE (login unchecked)".into(),
        ];

        if self.challenges() {
            lines.push(format!("Checks       One version check and at most {} distinct probes including the incident. One deadline includes downtime.", self.max_probes));
            lines.push("Limits       Internal retries and billed cost unknown. No billing cap or fallback. Separate directories do not guarantee isolation.".into());
        }

        if let Some(live) = self.runtime.live() {
            lines.push(format!(
                "Worker       Codex CLI {} (declared), model {}, read-only, ephemeral, no tools or application retries",
                live.cli_version, live.model
            ));
        }

        lines
    }
}
