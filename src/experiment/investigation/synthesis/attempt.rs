//! One intent and at most one completion. Reconstruct both bindings from
//! recorded inputs before a result can be displayed or replayed.

use serde::{Deserialize, Serialize};

use super::super::{
    research::{Delivery, FailureKind},
    valid_attempt_id,
};
use super::{Error, MAX_MS, MAX_REPLY, Request, Response, Terminal, digest, response::Invalid};
use crate::experiment::{
    process::{LIMIT, Status},
    worker::{Observation, Usage},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Attempt {
    pub id: String,
    pub owner: String,
    pub started_unix_ms: u64,
    pub deadline_unix_ms: u64,
    parent_attempt_id: String,
    pub requested_model: String,
    billed_cost: String,
    request_sha256: String,
    pub request_id: String,
    pub completion: Option<Completion>,
}

impl Attempt {
    pub(super) fn new(
        terminal: &Terminal,
        recorded: u64,
        id: String,
        owner: &str,
        started: u64,
    ) -> Result<Self, Error> {
        let request = terminal.request.as_ref().map_err(|_| invalid())?;

        if started >= terminal.deadline {
            return Err(Error::DeadlineExpired);
        }

        if started < recorded
            || !valid_attempt_id(&id)
            || owner.is_empty()
            || owner.len() > 96
            || !owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(invalid());
        }

        let request_sha256 = digest(&serde_json::to_vec(request)?);
        let deadline = terminal.deadline.min(started.saturating_add(MAX_MS));
        let identity = (
            "tho.synthesis.request.v1",
            &terminal.history_sha256,
            recorded,
            &id,
            owner,
            started,
            deadline,
            &request_sha256,
        );
        Ok(Self {
            request_id: digest(&serde_json::to_vec(&identity)?),
            id,
            owner: owner.into(),
            started_unix_ms: started,
            deadline_unix_ms: deadline,
            parent_attempt_id: terminal.parent_attempt_id.clone().ok_or_else(invalid)?,
            requested_model: terminal
                .runtime
                .live()
                .ok_or_else(invalid)?
                .model
                .to_owned(),
            billed_cost: "unknown".into(),
            request_sha256,
            completion: None,
        })
    }

    pub fn matches(&self, request: &Request) -> bool {
        serde_json::to_vec(request).is_ok_and(|bytes| digest(&bytes) == self.request_sha256)
    }

    pub(super) fn verify(&self, terminal: &Terminal, recorded: u64) -> Result<(), Error> {
        let expected = Self::new(
            terminal,
            recorded,
            self.id.clone(),
            &self.owner,
            self.started_unix_ms,
        )?;

        if self.deadline_unix_ms != expected.deadline_unix_ms
            || self.parent_attempt_id != expected.parent_attempt_id
            || self.requested_model != expected.requested_model
            || self.billed_cost != expected.billed_cost
            || self.request_sha256 != expected.request_sha256
            || self.request_id != expected.request_id
        {
            return Err(invalid());
        }

        if let Some(done) = &self.completion {
            done.verify(self, terminal)?;
        }

        Ok(())
    }

    pub(super) fn audit(&self) -> String {
        let mut text = format!(
            "\nSynthesis    attempt {} (owner {}) after {}\nRequest      {}\nStdin SHA-256 {}\nModel        {} requested, deadline {} Unix ms",
            self.id,
            self.owner,
            self.parent_attempt_id,
            self.request_id,
            self.request_sha256,
            self.requested_model,
            self.deadline_unix_ms
        );

        if let Some(done) = &self.completion {
            text.push_str(&format!(
                "\nReply        {} ({} ms, {})\nModel        {} observed, usage {}, billed cost unknown",
                done.response_id, done.elapsed_ms, done.status,
                done.observation.observed_model.as_deref().unwrap_or("unknown"),
                Usage::describe(done.observation.usage)
            ));

            if let Some(delivery) = done.delivery {
                text.push_str(&delivery.audit(&done.observation));
            }
        } else {
            text.push_str("\nWorker       intent outstanding, usage and billed cost unknown");
        }

        text
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Completion {
    pub elapsed_ms: u64,
    finished_unix_ms: u64,
    #[serde(
        default,
        deserialize_with = "Delivery::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub delivery: Option<Delivery>,
    pub status: Status,
    pub observation: Observation,
    pub disposition: Disposition,
    response_id: String,
}

impl Completion {
    pub fn new(
        attempt: &Attempt,
        elapsed_ms: u64,
        finished_unix_ms: u64,
        delivery: Option<Delivery>,
        status: Status,
        observation: Observation,
        disposition: Disposition,
    ) -> Result<Self, Error> {
        let mut done = Self {
            elapsed_ms,
            finished_unix_ms,
            delivery,
            status,
            observation,
            disposition,
            response_id: String::new(),
        };

        if done.status == Status::Cancelled || done.disposition == Disposition::Cancelled {
            done.disposition = Disposition::Cancelled;
        } else if done.expired(attempt) {
            done.disposition = Disposition::Expired;
        }

        done.response_id = done.identity(&attempt.request_id)?;
        Ok(done)
    }

    fn expired(&self, attempt: &Attempt) -> bool {
        self.status == Status::Timeout
            || self.finished_unix_ms >= attempt.deadline_unix_ms
            || self.elapsed_ms
                >= attempt
                    .deadline_unix_ms
                    .saturating_sub(attempt.started_unix_ms)
    }

    fn verify(&self, attempt: &Attempt, terminal: &Terminal) -> Result<(), Error> {
        let runtime = &terminal.runtime;
        let request = terminal.request.as_ref().map_err(|_| invalid())?;

        if self.response_id != self.identity(&attempt.request_id)?
            || self.finished_unix_ms < attempt.started_unix_ms
            || !Delivery::valid(
                self.delivery,
                runtime,
                &self.status,
                &self.observation,
                match self.disposition {
                    Disposition::Failed(cause) => Some(cause),
                    _ => None,
                },
                matches!(
                    self.disposition,
                    Disposition::Cancelled | Disposition::Expired
                ),
            )
            || matches!(&self.status, Status::Io(text) if text != "worker I/O failed")
        {
            return Err(invalid());
        }

        let different = self
            .observation
            .observed_model
            .as_ref()
            .is_some_and(|m| m != &attempt.requested_model);

        match &self.disposition {
            Disposition::Cancelled => Ok(()),
            _ if self.status == Status::Cancelled => Err(invalid()),
            Disposition::Expired if self.expired(attempt) => Ok(()),
            _ if self.expired(attempt) => Err(invalid()),
            Disposition::Failed(reason)
                if reason.consistent(&self.status, &self.observation, different) =>
            {
                Ok(())
            }
            _ if different || self.status != Status::Exit(0) => Err(invalid()),
            Disposition::Accepted { reply } | Disposition::Abstained { reply }
                if Disposition::check(reply.clone(), request) == self.disposition =>
            {
                Ok(())
            }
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
                Ok(())
            }
            _ => Err(invalid()),
        }
    }

    fn identity(&self, request_id: &str) -> Result<String, Error> {
        let identity = (
            "tho.synthesis.response.v1",
            request_id,
            self.elapsed_ms,
            self.finished_unix_ms,
            &self.status,
            &self.observation,
            &self.disposition,
        );

        let bytes = match self.delivery {
            None => serde_json::to_vec(&identity)?,
            Some(delivery) => serde_json::to_vec(&(identity, delivery))?,
        };

        Ok(digest(&bytes))
    }
}

// Preserve admitted responses verbatim. Rejected messages can contain
// private diagnostics, so only their size, hash and reason survive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Disposition {
    Accepted {
        reply: String,
    },
    Abstained {
        reply: String,
    },
    Invalid {
        problem: Invalid,
        bytes: usize,
        sha256: String,
    },
    Failed(FailureKind),
    Expired,
    Cancelled,
}

impl Disposition {
    pub fn check(reply: String, request: &Request) -> Self {
        match Response::read(&reply, request) {
            Ok(response) if response.abstention.is_empty() => Self::Accepted { reply },
            Ok(_) => Self::Abstained { reply },
            Err(problem) => Self::Invalid {
                problem,
                bytes: reply.len(),
                sha256: digest(reply.as_bytes()),
            },
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Accepted { .. } => "worker interpretation, root cause unconfirmed".into(),
            Self::Abstained { .. } => "worker abstained".into(),
            Self::Invalid { problem, .. } => problem.to_string(),
            Self::Failed(kind) => kind.to_string(),
            Self::Expired => "time limit reached".into(),
            Self::Cancelled => "cancelled".into(),
        }
    }
}

fn invalid() -> Error {
    Error::Invalid("inconsistent synthesis attempt or reply".into())
}
