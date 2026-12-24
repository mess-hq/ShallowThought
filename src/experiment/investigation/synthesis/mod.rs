//! A final, optional reading of a checked investigation. Nothing from this
//! module participates in research, choosing probes or assessing their output.

mod attempt;
mod checkpoint;
mod request;
mod response;
mod terminal;

pub(in crate::experiment) use attempt::{Attempt, Completion, Disposition};
pub(in crate::experiment) use checkpoint::{Checkpoint, Skip};
pub(in crate::experiment) use request::Request;
pub(in crate::experiment) use response::Response;
pub(in crate::experiment) use terminal::Terminal;

use serde::{Deserialize, Serialize};

use super::super::bundle::digest;
use super::Error;

pub(in crate::experiment) const SCHEMA: &str = include_str!("response.schema.json");
pub(in crate::experiment) const MAX_MS: u64 = 60_000;
const WIRE_VERSION: u32 = 1;
const MAX_REQUEST: usize = 64 * 1024;
const MAX_REPLY: usize = 4096;
const MAX_ANSWER: usize = 240;
const MAX_CHECK: usize = 96;
const MAX_UNCERTAINTY: usize = 80;
const MAX_CITATIONS: usize = 8;

// Only valid JSON replies are nested as strings. Quotes, backslashes and
// legal whitespace can double in size. Other controls are already escaped.
// The 16 KiB covers terms, attempt metadata and digests, including the
// digest of the request. The request itself is reconstructed.
pub(super) const RECORD_ALLOWANCE: usize = 2 * MAX_REPLY + 16 * 1024;
const DISCLOSURE: &str = "public question, requirements and framing, checked observations including matches, attributed claims and tested predictions, contradictions, survivors, stop reason, uncertainty and response contract";
const ELIGIBILITY: &str = "Only after completed challenge research tests a frozen prediction on unchanged input. Never after abstention or an unresolved result.";
const CONTROLS: &str = "One extra fresh read-only Codex attempt in the same slot with the same runtime and grant. No tools, probes, application retries or fallback.";
const COST: &str = "May consume quota. Provider retries and billed cost unknown. No billing cap.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Mode {
    BriefV1,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Terms {
    mode: Mode,
    record_version: u32,
    request_version: u32,
    response_version: u32,
    disclosure: String,
    eligibility: String,
    controls: String,
    cost: String,
    instructions_sha256: String,
    schema_sha256: String,
    max_attempts: usize,
    max_elapsed_ms: u64,
    max_request_bytes: usize,
    max_reply_bytes: usize,
    max_answer_bytes: usize,
    max_check_bytes: usize,
    max_uncertainty_bytes: usize,
    max_citations_per_part: usize,
}

impl Terms {
    pub(super) fn new(mode: Mode, record_version: u32) -> Self {
        Self {
            mode,
            record_version,
            request_version: WIRE_VERSION,
            response_version: WIRE_VERSION,
            disclosure: DISCLOSURE.into(),
            eligibility: ELIGIBILITY.into(),
            controls: if record_version == super::research::PORTABLE {
                "One extra fresh, tool-free attempt in the same slot with the same runtime and grant. No probes, application retries or fallback.".into()
            } else {
                CONTROLS.into()
            },
            cost: COST.into(),
            instructions_sha256: digest(request::INSTRUCTIONS.as_bytes()),
            schema_sha256: digest(SCHEMA.as_bytes()),
            max_attempts: 1,
            max_elapsed_ms: MAX_MS,
            max_request_bytes: MAX_REQUEST,
            max_reply_bytes: MAX_REPLY,
            max_answer_bytes: MAX_ANSWER,
            max_check_bytes: MAX_CHECK,
            max_uncertainty_bytes: MAX_UNCERTAINTY,
            max_citations_per_part: MAX_CITATIONS,
        }
    }

    pub(super) fn preview(&self) -> Vec<String> {
        vec![
            format!(
                "Synthesis    brief-v1, evidence v{}. {}",
                self.record_version, self.eligibility
            ),
            format!("Worker       {}", self.controls),
            format!("Sends        {}", self.disclosure),
            format!("Instructions SHA-256 {}", self.instructions_sha256),
            format!("Schema       SHA-256 {}", self.schema_sha256),
            format!(
                "Limits       Up to {} seconds of remaining time, {} request bytes, {} reply bytes. No reserved time.",
                self.max_elapsed_ms / 1000,
                self.max_request_bytes,
                self.max_reply_bytes
            ),
            format!(
                "Response     v{} answer or abstention ({} bytes), optional check for human review ({} bytes) and uncertainty ({} bytes), up to {} citations per part",
                self.response_version,
                self.max_answer_bytes,
                self.max_check_bytes,
                self.max_uncertainty_bytes,
                self.max_citations_per_part
            ),
            format!("Cost         {}", self.cost),
        ]
    }
}
