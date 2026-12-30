//! A durable intent precedes every effect. The next intent and the final
//! report come from the same replay of observations, never a stored verdict.

mod display;
mod replay;

pub(super) use display::read;

use super::*;
use crate::experiment::{execution::Record, process::Capture};
use protocol::Observations;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Run {
    pub grant: Confirmation,
    pub owner: String,
    pub admitted_ms: u64,
    pub attempts: Vec<Intent>,
    pub closed: Option<go::Closed>,
    pub stop: Option<Stop>,
    pub settled_ms: Option<u64>,
}

impl Run {
    pub fn id(&self) -> &str {
        self.grant.id()
    }

    pub fn tested(&self) -> &Tested {
        &self.grant.terms.tested
    }

    pub fn held(&self) -> bool {
        self.settled_ms.is_none()
    }

    pub fn latest(&self) -> Result<u64> {
        Ok(self.replay()?.latest)
    }

    pub fn pending(&self) -> bool {
        self.attempts.last().is_some_and(|a| a.receipt.is_none())
    }

    pub fn guarded(&self) -> bool {
        self.attempts.len() > protocol::ORDER.len()
    }

    pub fn accounted(&self) -> bool {
        !self.pending()
            && (!self.guarded() || self.closed.as_ref().is_some_and(|c| c.confirmed(self.id())))
    }

    pub fn verify(&self, prior: &Option<String>, approval: &Option<String>) -> Result<()> {
        self.grant.verify()?;
        let terms = &self.grant.terms;
        ensure(
            !self.owner.is_empty()
                && terms.previous == *prior
                && terms.reviewed == *approval
                && (terms.issued_ms..terms.until()).contains(&self.admitted_ms)
                && self.attempts.len() <= 6
                && self
                    .closed
                    .as_ref()
                    .is_none_or(|c| self.guarded() && c.confirmed(self.id())),
            "different reservation, authority or disposal",
        )?;

        if let Some(Stop::Rejected { sha256, row }) = &self.stop {
            ensure(
                self.guarded()
                    && self.pending()
                    && crate::experiment::execution::valid_hash(sha256)
                    && row
                        .as_ref()
                        .is_none_or(|r| hash(r).as_ref().ok() == Some(sha256)),
                "unrelated rejected observation",
            )?;
        }

        let analysis = self.replay()?;

        if let Some(at) = self.settled_ms {
            ensure(
                self.accounted()
                    && at >= analysis.latest
                    && (self.stop.is_some()
                        || (at < terms.until()
                            && (analysis.failure.is_some() || analysis.answers.is_some()))),
                "unconfirmed settlement",
            )?;
        }

        Ok(())
    }

    pub fn next(&self) -> Result<Option<Action>> {
        if !self.held() || self.stop.is_some() || self.closed.is_some() || self.pending() {
            return Ok(None);
        }

        self.replay()?.action(self, self.attempts.len())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Stop {
    Cancelled,
    Expired,
    Retired,
    InstallationChanged,
    CollectorUnavailable,
    LostCollector,
    LostGuard,
    Rejected {
        sha256: String,
        row: Option<Box<go::Row>>,
    },
    LostDisposal,
    OwnerLost,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub id: String,
    pub at_ms: u64,
    pub payload_sha256: String,
    pub progress: Option<Box<go::Row>>,
    pub receipt: Option<Receipt>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    pub at_ms: u64,
    pub scan: Option<Collection>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Collection {
    pub started: bool,
    pub capture: Capture,
}

/// A transient reconstruction. A recorded path, artifact hash or old command
/// can never be passed to a launcher on its own.
pub(super) enum Action {
    Collect(Vec<u8>),
    Build,
    Evaluate { input: String, artifact: String },
}

impl Action {
    pub fn intent(&self, run: &Run, index: usize, at_ms: u64) -> Intent {
        let (suffix, payload_sha256) = match self {
            Self::Collect(bytes) => (format!("scan-{}", index + 1), digest(bytes)),
            Self::Build => ("1".into(), run.tested().draft.source_sha256.clone()),
            Self::Evaluate { input, .. } => ("2".into(), digest(input.as_bytes())),
        };

        Intent {
            id: format!("{}-{suffix}", run.id()),
            at_ms,
            payload_sha256,
            progress: None,
            receipt: None,
        }
    }

    pub fn request<'a>(&'a self, intent: &'a Intent, tested: &'a Tested) -> controls::Request<'a> {
        let artifact = match self {
            Self::Evaluate { artifact, .. } => Some(artifact.as_str()),
            _ => None,
        };

        controls::Request {
            attempt: &intent.id,
            source_sha256: &tested.draft.source_sha256,
            input_sha256: artifact.map(|_| intent.payload_sha256.as_str()),
            artifact,
        }
    }
}

struct Analysis {
    observations: Observations,
    artifact: Option<String>,
    latest: u64,
    failure: Option<&'static str>,
    answers: Option<controls::Answers>,
    records: Vec<Record>,
}

impl Analysis {
    fn action(&self, run: &Run, index: usize) -> Result<Option<Action>> {
        if self.failure.is_some() || self.answers.is_some() {
            return Ok(None);
        }

        Ok(Some(match index {
            index @ 0..=3 => {
                Action::Collect(protocol::request(run.id(), &run.grant.terms.setup, index)?)
            }
            4 => Action::Build,
            5 => Action::Evaluate {
                input: self.observations.input()?,
                artifact: self.artifact.clone().ok_or(Failure::Missing)?,
            },
            _ => return Err(Failure::Missing),
        }))
    }
}
