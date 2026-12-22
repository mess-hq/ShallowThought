//! The request is public. Its association with a particular run and
//! attempt stays with the owner. Both links are recomputed on every read.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::super::{Spec, evidence::Observation, valid_attempt_id};
use super::{Error, LIMIT, MAX_REPLY, Proposal, Request, digest, proposal::Invalid, worker};
use crate::experiment::{evaluate::Contract, process::Status};

#[derive(Clone, Copy)]
pub(in crate::experiment) struct Context<'a> {
    pub run_id: &'a str,
    pub plan_id: &'a str,
    pub deadline_ms: u64,
    pub parent_attempt_id: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Attempt {
    pub id: String,
    pub owner: String,
    pub started_unix_ms: u64,
    pub parent_observation_sha256: String,
    pub request: Request,
    pub request_id: String,
    pub completion: Option<Completion>,
}

impl Attempt {
    pub fn new(
        context: Context<'_>,
        spec: &Spec,
        contract: &Contract,
        parent: &Observation,
        id: String,
        owner: &str,
        started_unix_ms: u64,
    ) -> Result<Self, Error> {
        let remaining = context
            .deadline_ms
            .checked_sub(started_unix_ms)
            .filter(|n| *n > 0)
            .ok_or(Error::DeadlineExpired)?;
        let request = Request::new(spec, contract, parent, remaining)?;
        let parent_observation_sha256 = digest(&serde_json::to_vec(parent)?);
        let request_id = digest(&serde_json::to_vec(&(
            "tho.research.request.v1",
            context.run_id,
            context.plan_id,
            context.deadline_ms,
            context.parent_attempt_id,
            &parent_observation_sha256,
            &id,
            owner,
            started_unix_ms,
            &request,
        ))?);
        Ok(Self {
            id,
            owner: owner.into(),
            started_unix_ms,
            parent_observation_sha256,
            request,
            request_id,
            completion: None,
        })
    }

    pub fn describe(&self) -> String {
        let mut text = format!(
            "Research     attempt {} (owner {})\nRequest      {}",
            self.id, self.owner, self.request_id
        );

        if let Some(done) = &self.completion {
            text.push_str(&format!(
                "\nReply        {}\nWorker       {} ({} ms, {})\nModel        {} observed, usage {}, billed cost unknown",
                done.response_id, done.disposition.describe(), done.elapsed_ms, done.status,
                done.observation.observed_model.as_deref().unwrap_or("unknown"),
                worker::Usage::describe(done.observation.usage),
            ));
        }

        text
    }

    pub fn verify(
        &self,
        context: Context<'_>,
        spec: &Spec,
        contract: &Contract,
        parent: &Observation,
    ) -> Result<Option<Proposal>, Error> {
        let rebuilt = Self::new(
            context,
            spec,
            contract,
            parent,
            self.id.clone(),
            &self.owner,
            self.started_unix_ms,
        )?;

        if !valid_attempt_id(&self.id)
            || self.owner.is_empty()
            || self.owner.len() > 96
            || !self
                .owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || self.request != rebuilt.request
            || self.parent_observation_sha256 != rebuilt.parent_observation_sha256
            || self.request_id != rebuilt.request_id
        {
            return Err(Error::Invalid(
                "inconsistent research request or parent".into(),
            ));
        }

        let Some(done) = &self.completion else {
            return Ok(None);
        };
        let model = spec
            .research
            .as_ref()
            .and_then(|p| p.runtime.live())
            .ok_or_else(inconsistent)?
            .model;

        if done.response_id != done.identity(&self.request_id)?
            || done.finished_unix_ms < self.started_unix_ms
            || !done.observation.valid_codex()
            || matches!(&done.status, Status::Io(text) if text != "worker I/O failed")
        {
            return Err(inconsistent());
        }

        let expired = done.finished_unix_ms >= context.deadline_ms
            || done.elapsed_ms >= context.deadline_ms - self.started_unix_ms
            || done.status == Status::Timeout;
        let different = done
            .observation
            .observed_model
            .as_deref()
            .is_some_and(|m| m != model);

        match &done.disposition {
            Disposition::Cancelled => Ok(None),
            _ if done.status == Status::Cancelled => Err(inconsistent()),
            Disposition::Expired if expired => Ok(None),
            _ if expired => Err(inconsistent()),
            Disposition::Failed(FailureKind::Model) if !different => Err(inconsistent()),
            Disposition::Failed(FailureKind::Process) if done.status == Status::Exit(0) => {
                Err(inconsistent())
            }
            Disposition::Failed(FailureKind::Launch)
                if !matches!(done.status, Status::Io(_))
                    || done.observation.observed_model.is_some()
                    || done.observation.usage.is_some() =>
            {
                Err(inconsistent())
            }
            Disposition::Failed(_) => Ok(None),
            _ if done.status != Status::Exit(0) || different => Err(inconsistent()),
            Disposition::Invalid {
                problem,
                bytes,
                sha256,
            } if *bytes <= LIMIT
                && (*bytes > MAX_REPLY) == (*problem == Invalid::Oversized)
                && sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
            {
                Ok(None)
            }
            Disposition::Accepted { answer } => Proposal::read(answer, &self.request)
                .map(Some)
                .map_err(|_| inconsistent()),
            _ => Err(inconsistent()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Completion {
    pub elapsed_ms: u64,
    pub finished_unix_ms: u64,
    pub status: Status,
    pub observation: worker::Observation,
    pub disposition: Disposition,
    pub response_id: String,
}

impl Completion {
    pub fn new(
        attempt: &Attempt,
        elapsed_ms: u64,
        finished_unix_ms: u64,
        status: Status,
        observation: worker::Observation,
        disposition: Disposition,
    ) -> Result<Self, Error> {
        let mut result = Self {
            elapsed_ms,
            finished_unix_ms,
            status,
            observation,
            disposition,
            response_id: String::new(),
        };
        result.response_id = result.identity(&attempt.request_id)?;
        Ok(result)
    }

    fn identity(&self, request_id: &str) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(&(
            "tho.research.response.v1",
            request_id,
            self.elapsed_ms,
            self.finished_unix_ms,
            &self.status,
            &self.observation,
            &self.disposition,
        ))?))
    }
}

// Keep the exact admitted final message. A failed or malformed response
// can contain private diagnostics, so retain only safe structured facts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Disposition {
    Accepted {
        answer: String,
    },
    Invalid {
        problem: Invalid,
        bytes: usize,
        sha256: String,
    },
    Failed(FailureKind),
    Cancelled,
    Expired,
}

impl Disposition {
    pub fn check(answer: String, request: &Request) -> Self {
        match Proposal::read(&answer, request) {
            Ok(_) => Self::Accepted { answer },
            Err(problem) => Self::Invalid {
                problem,
                bytes: answer.len(),
                sha256: digest(answer.as_bytes()),
            },
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Accepted { .. } => "accepted research reply".into(),
            Self::Invalid { problem, .. } => problem.to_string(),
            Self::Failed(cause) => cause.to_string(),
            Self::Cancelled => "research cancelled".into(),
            Self::Expired => "research deadline expired".into(),
        }
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Error, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum FailureKind {
    #[error("worker could not start")]
    Launch,
    #[error("worker process failed")]
    Process,
    #[error("invalid provider event stream")]
    Protocol,
    #[error("worker reported a different model")]
    Model,
    #[error("worker quota exhausted")]
    Quota,
    #[error("worker authentication missing")]
    Unauthenticated,
    #[error("worker refused the request")]
    Refused,
}

fn inconsistent() -> Error {
    Error::Invalid("inconsistent research attempt or response".into())
}
