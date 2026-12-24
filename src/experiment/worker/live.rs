//! Only the protocol crosses the adapter boundary. Private streams are
//! consumed here, before any completion can reach status or the journal.

use std::fs::File;
use std::io::{self, Seek, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::provider::{Launch, identifier};
use super::{Assignment, Capture, Dispatch, Disposition, Event, Response, Status, digest, failure};

pub(super) const SCHEMA: &str = r#"{"type":"object","properties":{"claim":{"type":"string"},"source":{"type":"string"}},"required":["claim","source"],"additionalProperties":false}"#;

pub(super) fn prompt(dir: &Path, task: &Assignment, baseline: &[u8]) -> io::Result<File> {
    // Historical plans did not carry requirements. Keep their exact stdin,
    // including the introduction, without mixing it into a new assignment.
    let (subject, requirements) = match &task.requirements {
        Some(text) => ("assignment", text.as_str()),
        None => (
            "deduplication assignment",
            "Define func dedup(input []int) []int using the standard library only. Keep first-occurrence order, leave the input unchanged, preserve nil and non-nil empty slices.",
        ),
    };
    // A private seekable file avoids argv disclosure and blocking the
    // supervisor on a child that stops reading its input.
    let mut prompt = tempfile::tempfile_in(dir)?;
    writeln!(
        prompt,
        "Propose one Go implementation for this {subject}. Return only a JSON object with a short claim and the entire source for candidate.go. Do not use tools or write files. Begin the file with package main on its own line. {requirements} Do not include main or tests. State a claim, not test results.\nQuestion: {}\nPinned baseline:",
        task.question
    )?;
    prompt.write_all(baseline)?;
    prompt.rewind()?;
    Ok(prompt)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    pub claim: String,
    pub source: String,
}

// A decoder can only return a proposal or a terminal failure. Static
// diagnostics keep native free text out of journals and user-facing errors.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum ProtocolError {
    Quota,
    Unauthenticated,
    Refused,
    Invalid(&'static str),
}

impl From<ProtocolError> for Disposition {
    fn from(error: ProtocolError) -> Self {
        match error {
            ProtocolError::Quota => Self::Quota,
            ProtocolError::Unauthenticated => Self::Unauthenticated,
            ProtocolError::Refused => Self::Refused,
            ProtocolError::Invalid(message) => failure(message),
        }
    }
}

// Preserve the v4 field order. New workers can report partial observations
// without turning an absent count into a zero.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    deny_unknown_fields,
    expecting = "a token usage object in worker evidence"
)]
pub(in crate::experiment) struct Usage {
    pub input_tokens: Option<u64>,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_output_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncached_input_tokens: Option<u64>,
}

impl Usage {
    pub(super) fn empty(self) -> bool {
        self.input_tokens == Some(0)
            && self.output_tokens == Some(0)
            && self.cached_input_tokens.unwrap_or(0) == 0
            && self.cache_write_input_tokens.unwrap_or(0) == 0
            && self.reasoning_output_tokens.unwrap_or(0) == 0
            && self.uncached_input_tokens.is_none()
    }

    pub(super) fn valid_legacy(self) -> bool {
        let (Some(input), Some(output)) = (self.input_tokens, self.output_tokens) else {
            return false;
        };
        (input != 0 || output != 0) && self.uncached_input_tokens.is_none() && self.valid()
    }

    fn valid(self) -> bool {
        // An explicit uncached component denotes a disjoint breakdown.
        // Never trust a contradictory total, including on offline replay.
        if let Some(n) = self.uncached_input_tokens {
            match (self.cached_input_tokens, self.cache_write_input_tokens) {
                (Some(r), Some(w)) => {
                    let sum = n.checked_add(r).and_then(|v| v.checked_add(w));
                    if sum.is_none() || self.input_tokens != sum {
                        return false;
                    }
                }
                _ if self.input_tokens.is_some() => return false,
                _ => {}
            }
        }

        self != Self::default()
            && self
                .input_tokens
                .is_none_or(|n| self.cached_input_tokens.is_none_or(|read| read <= n))
            && self
                .output_tokens
                .is_none_or(|n| self.reasoning_output_tokens.is_none_or(|r| r <= n))
    }

    pub fn describe(usage: Option<Self>) -> String {
        let Some(u) = usage else {
            return "unknown".into();
        };
        let count = |n: Option<u64>| n.map_or_else(|| "unknown".to_owned(), |n| n.to_string());
        let uncached = u
            .uncached_input_tokens
            .map_or_else(String::new, |n| format!("{n} uncached, "));
        format!(
            "{} input ({uncached}{} cached, {} written to cache), {} output ({} reasoning) tokens",
            count(u.input_tokens),
            count(u.cached_input_tokens),
            count(u.cache_write_input_tokens),
            count(u.output_tokens),
            count(u.reasoning_output_tokens)
        )
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Observation {
    pub usage: Option<Usage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd: Option<serde_json::Number>,
}

impl Observation {
    pub fn is_empty(&self) -> bool {
        self.usage.is_none() && self.observed_model.is_none() && self.estimated_cost_usd.is_none()
    }

    pub fn valid_codex(&self) -> bool {
        self.observed_model.as_deref().is_none_or(identifier)
            && self.estimated_cost_usd.is_none()
            && self.usage.is_none_or(Usage::valid_legacy)
    }

    pub fn valid(&self, task: &Assignment, completed: bool) -> bool {
        if !completed || task.runtime.live().is_none() {
            return self.is_empty();
        }

        self.valid_for(&task.runtime)
    }

    pub fn valid_for(&self, runtime: &super::Runtime) -> bool {
        if runtime.evidence_version() == 4 {
            return self.valid_codex();
        }

        self.observed_model.as_deref().is_none_or(identifier)
            && self
                .estimated_cost_usd
                .as_ref()
                .is_none_or(|n| n.as_f64().is_some_and(|d| d >= 0.0))
            && self.usage.is_none_or(Usage::valid)
    }

    pub fn valid_research(&self, runtime: &super::Runtime) -> bool {
        self.valid_for(runtime)
            && (!matches!(runtime, super::Runtime::Claude { .. })
                || super::claude::reply_observation(self))
    }

    pub fn cost(&self) -> String {
        self.estimated_cost_usd
            .as_ref()
            .map_or_else(|| "unknown".to_string(), ToString::to_string)
    }
}

pub(super) fn normalize(
    launch: &Launch,
    dispatch: &Dispatch,
    dir: &Path,
    capture: &mut Capture,
    observation: &mut Observation,
) -> Result<(), Disposition> {
    let stdout = std::mem::take(&mut capture.stdout);
    let stderr = std::mem::take(&mut capture.stderr);
    let success = capture.status == Status::Exit(0);
    let task = &dispatch.assignment;
    let live = task
        .runtime
        .live()
        .ok_or_else(|| failure("missing live assignment"))?;
    let proposal = launch.proposal(&stdout, &stderr, success, observation);

    // An apparent answer never overrides supervisor termination or a
    // nonzero exit. Only a classified, non-retryable failure can add detail.
    if !success {
        if matches!(capture.status, Status::Exit(_))
            && let Err(
                reason @ (ProtocolError::Quota
                | ProtocolError::Unauthenticated
                | ProtocolError::Refused),
            ) = proposal
        {
            return Err(reason.into());
        }

        return Err(failure(&format!(
            "{} {}",
            live.provider.info().label,
            capture.status
        )));
    }

    let proposal = proposal?;

    if observation
        .observed_model
        .as_deref()
        .is_some_and(|model| model != live.model)
    {
        return Err(failure("worker reported a different model"));
    }

    let source = proposal.source.as_bytes();

    if proposal.claim.trim().is_empty()
        || source.is_empty()
        || source.len() > task.max_candidate_bytes
    {
        return Err(failure("invalid worker claim or source size"));
    }

    let event = Event {
        assignment_id: dispatch.assignment_id.clone(),
        attempt_id: dispatch.attempt_id.clone(),
        result: Response::Completed {
            claim: proposal.claim,
            candidate_sha256: digest(source),
        },
    };
    let bytes = serde_json::to_vec(&event).map_err(|_| failure("invalid worker proposal"))?;

    if bytes.len() > task.max_event_bytes {
        return Err(failure("claim exceeds the worker event limit"));
    }

    File::create_new(dir.join(&task.output))
        .and_then(|mut file| file.write_all(source))
        .map_err(|_| failure("cannot materialize worker candidate"))?;
    capture.stdout = bytes;
    Ok(())
}
