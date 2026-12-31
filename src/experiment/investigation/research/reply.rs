//! The role comes from the owner's request. Share strict JSON decoding
//! and failure accounting without allowing either role to speak for the other.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{COUNT_LIMIT, Direction, Proposal, Request, Stage, digest, worker};
use crate::experiment::process::Status;

pub(in crate::experiment::investigation) enum Reply {
    Worker(Proposal),
    Director(Direction),
}

impl Reply {
    pub(super) fn read(answer: &str, request: &Request) -> Result<Self, Invalid> {
        match request.stage() {
            Stage::Direct => Direction::read(answer, request).map(Self::Director),
            _ => Proposal::read(answer, request).map(Self::Worker),
        }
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
        match Reply::read(&answer, request) {
            Ok(_) => Self::Accepted { answer },
            Err(problem) => Self::Invalid {
                problem,
                bytes: answer.len(),
                sha256: digest(answer.as_bytes()),
            },
        }
    }

    pub(super) fn for_stage(&self, stage: Stage) -> String {
        match self {
            Self::Failed(reason) => reason.for_stage(stage),
            _ => self.describe(),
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

impl FailureKind {
    pub(in crate::experiment::investigation) fn for_stage(self, stage: Stage) -> String {
        match stage {
            Stage::Direct => self.to_string().replacen("worker", "provider", 1),
            _ => self.to_string(),
        }
    }

    pub fn consistent(
        self,
        status: &Status,
        observation: &worker::Observation,
        different: bool,
    ) -> bool {
        match self {
            Self::Protocol => *status == Status::Exit(0),
            Self::Model => *status == Status::Exit(0) && different,
            Self::Process => *status != Status::Exit(0),
            Self::Launch => {
                matches!(status, Status::Io(_))
                    && observation.observed_model.is_none()
                    && observation.usage.is_none()
            }
            Self::Quota | Self::Unauthenticated | Self::Refused => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Error, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Invalid {
    #[error("reply exceeds the byte limit")]
    Oversized,
    #[error("malformed research reply")]
    Malformed,
    #[error("expected a reasoned abstention or 2–{COUNT_LIMIT} competing explanations")]
    Alternatives,
    #[error("wrong number of new explanations for this turn")]
    RivalCount,
    #[error("stale parent or incorrect observation citations")]
    History,
    #[error("invalid or repeated explanation ID or invalid explanation text")]
    Explanation,
    #[error("citation does not match the first differing byte of the observation")]
    Citation,
    #[error("expected one bounded prediction per unused probe")]
    Predictions,
    #[error("redundant explanations have identical predictions")]
    Redundant,
    #[error("director action is unavailable")]
    Action,
    #[error("expected a short, single-line director reason")]
    Reason,
}

impl Invalid {
    // Private malformed text is discarded. At minimum its classification
    // must be one the decoder for this role could have returned.
    pub(super) fn possible(self, stage: Stage) -> bool {
        match self {
            Self::Oversized | Self::Malformed | Self::History => true,
            Self::Action | Self::Reason => stage == Stage::Direct,
            Self::Alternatives => stage == Stage::Propose,
            Self::RivalCount => matches!(stage, Stage::Challenge | Stage::Reopen | Stage::Rival),
            Self::Explanation | Self::Citation | Self::Predictions | Self::Redundant => {
                stage != Stage::Direct
            }
        }
    }
}

pub(super) fn decode<T: serde::de::DeserializeOwned + Serialize>(
    message: &str,
    limit: usize,
) -> Result<T, Invalid> {
    if message.len() > limit {
        return Err(Invalid::Oversized);
    }

    let reply: T = serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;
    // Derived structs also accept positional arrays. Require named
    // objects at every depth after the typed decoder has checked keys.
    let original: serde_json::Value =
        serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;

    if serde_json::to_value(&reply).map_err(|_| Invalid::Malformed)? != original {
        return Err(Invalid::Malformed);
    }

    Ok(reply)
}
