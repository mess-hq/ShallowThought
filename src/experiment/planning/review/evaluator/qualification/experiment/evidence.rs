//! A durable intent precedes every effect. The next intent and the final
//! report come from the same replay of observations, never a stored verdict.

mod display;
mod finding;
mod replay;

pub(super) use display::inspect;
#[cfg(test)]
pub(super) use display::read;

use super::*;
use crate::experiment::{execution::Record, process::Capture};
use protocol::Observations;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Run {
    pub grant: Confirmation,
    pub owner: String,
    /// All *_us timestamps in the run are offsets from the grant origin.
    pub admitted_us: u64,
    pub attempts: Vec<Intent>,
    pub disposal: Option<Disposal>,
    pub stop: Option<Stop>,
    pub settled_us: Option<u64>,
}

impl Run {
    pub fn id(&self) -> &str {
        self.grant.id()
    }

    pub fn tested(&self) -> &Tested {
        &self.grant.terms.tested
    }

    pub fn held(&self) -> bool {
        self.settled_us.is_none()
    }

    pub fn complete(&self) -> Result<bool> {
        Ok(self.replay()?.complete(self))
    }

    pub fn cancellable(&self) -> bool {
        self.held()
            && self.stop.is_none()
            && self.disposal.is_none()
            && self
                .attempts
                .last()
                .is_none_or(|intent| intent.loss.is_none())
    }

    pub fn latest(&self) -> Result<u64> {
        Ok(self.replay()?.latest)
    }

    pub fn pending(&self) -> bool {
        self.attempts.last().is_some_and(|a| a.receipt.is_none())
    }

    pub fn guarded(&self) -> bool {
        self.attempts
            .get(self.grant.terms.setup.build_index())
            .is_some_and(|build| {
                !matches!(
                    build.receipt.as_ref().map(|r| &r.outcome),
                    Some(Outcome::Unsent)
                )
            })
    }

    pub fn accounted(&self) -> bool {
        !self.pending()
            && (!self.guarded()
                || matches!(&self.disposal, Some(Disposal::Confirmed(c)) if c.confirmed(self.id())))
    }

    pub(super) fn attempt_limit(&self) -> usize {
        // In addition to the scans, reserve one build and at most one
        // evaluator invocation per block.
        self.grant.terms.order.len()
            + if self.tested().poll_plan.is_some() {
                3
            } else {
                2
            }
    }

    pub fn verify(&self, prior: &Option<String>, approval: &Option<String>) -> Result<()> {
        self.grant.verify()?;
        let terms = &self.grant.terms;
        ensure(
            !self.owner.is_empty()
                && terms.previous == *prior
                && terms.reviewed == *approval
                && self.admitted_us < terms.window_us()
                && self.attempts.len() <= self.attempt_limit()
                && self
                    .disposal
                    .as_ref()
                    .is_none_or(|d| self.guarded() && d.consistent(self.id())),
            "different reservation, authority or disposal",
        )?;

        let analysis = self.replay()?;

        if let Some(at) = self.settled_us {
            ensure(
                self.accounted()
                    && at >= analysis.latest
                    && (self.stop.is_some()
                        || (at < terms.window_us()
                            && (analysis.failure.is_some() || analysis.answers.is_some()))),
                "unconfirmed settlement",
            )?;
        }

        Ok(())
    }

    pub fn next(&self) -> Result<Option<Action>> {
        if !self.held() || self.stop.is_some() || self.disposal.is_some() || self.pending() {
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
    InsufficientBudget,
    OwnerLost,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Disposal {
    Confirmed(go::Closed),
    Lost(Option<go::Closed>),
}

impl Disposal {
    fn consistent(&self, id: &str) -> bool {
        match self {
            Self::Confirmed(closed) => closed.confirmed(id),
            Self::Lost(witness) => witness.as_ref().is_none_or(|c| !c.confirmed(id)),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub id: String,
    pub at_us: u64,
    pub payload_sha256: String,
    pub progress: Option<Box<Checkpoint>>,
    pub receipt: Option<Receipt>,
    pub loss: Option<Loss>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Checkpoint {
    pub at_us: u64,
    pub row: go::Row,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    pub at_us: u64,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Outcome {
    Scan(Box<Collection>),
    Guarded,
    Unsent,
}

/// A witnessed loss cannot fill the receipt or override a retirement.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Loss {
    pub at_us: u64,
    pub cause: Cause,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Cause {
    LostCollector(Capture),
    LostGuard,
    Rejected {
        sha256: String,
        row: Option<Box<go::Row>>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Collection {
    pub started: bool,
    pub capture: Capture,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measurement: Option<poll::Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recheck: Option<TreeCheck>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TreeCheck {
    pub scan_end_us: u64,
    pub matched: bool,
}

/// A transient reconstruction. A recorded path, artifact hash or old command
/// can never be passed to a launcher on its own.
pub(super) enum Action {
    Collect(Vec<u8>),
    Build,
    Evaluate { input: String, artifact: String },
}

impl Action {
    pub fn intent(&self, run: &Run, index: usize, at_us: u64) -> Intent {
        let (suffix, payload_sha256) = match self {
            Self::Collect(bytes) => {
                let scan = if index > run.grant.terms.setup.build_index() {
                    index - 1
                } else {
                    index + 1
                };

                (format!("scan-{scan}"), digest(bytes))
            }
            Self::Build => ("1".into(), run.tested().draft.source_sha256.clone()),
            Self::Evaluate { input, .. } => {
                let phase = if index == run.grant.terms.setup.build_index() + 1 {
                    "2"
                } else {
                    "3"
                };

                (phase.into(), digest(input.as_bytes()))
            }
        };

        Intent {
            id: format!("{}-{suffix}", run.id()),
            at_us,
            payload_sha256,
            progress: None,
            receipt: None,
            loss: None,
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
    poll: poll::Progress,
    artifact: Option<String>,
    latest: u64,
    failure: Option<&'static str>,
    late: bool,
    answers: Option<controls::Answers>,
    records: Vec<Record>,
}

impl Analysis {
    fn complete(&self, run: &Run) -> bool {
        !run.held()
            && run.stop.is_none()
            && !self.late
            && self.failure.is_none()
            && self.answers.is_some()
    }

    fn action(&self, run: &Run, index: usize) -> Result<Option<Action>> {
        if self.late || self.failure.is_some() || self.answers.is_some() {
            return Ok(None);
        }

        let setup = match &run.grant.terms.setup {
            Plan::Profile(setup) => setup,
            Plan::Poll(plan) => {
                return self
                    .poll
                    .action(plan, run.id(), index, self.artifact.as_ref())
                    .map(Some);
            }
        };

        Ok(Some(match index {
            index @ 0..=3 => Action::Collect(protocol::request(run.id(), setup, index)?),
            4 => Action::Build,
            5 => Action::Evaluate {
                input: self.observations.input()?,
                artifact: self.artifact.clone().ok_or(Failure::Missing)?,
            },
            _ => return Err(Failure::Missing),
        }))
    }
}
