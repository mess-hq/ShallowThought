//! A checked call has two independent process boundaries. Only a settled
//! attempt can say a prompt was withheld. An intent alone proves neither.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::FailureKind;
use crate::experiment::{
    process::Status,
    worker::{Observation, Policy, Runtime},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Delivery {
    #[error("login check could not start, no prompt sent")]
    CheckNotStarted,
    #[error("login unconfirmed, no prompt sent")]
    LoginUnconfirmed,
    #[error("login confirmed, paused before prompt delivery")]
    Paused,
    #[error("login confirmed, cancelled before prompt delivery")]
    Cancelled,
    #[error("login confirmed, deadline reached before prompt delivery")]
    Expired,
    #[error("login confirmed, authority or selection changed, no prompt sent")]
    Changed,
    #[error("login confirmed, model process could not start")]
    ModelNotStarted,
    #[error("login confirmed, model process started")]
    ModelStarted,
}

impl Delivery {
    // Direct histories omit this field entirely. An explicit null would
    // otherwise disappear when recomputing the historical response ID.
    pub fn present<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Self>, D::Error> {
        Self::deserialize(input).map(Some)
    }

    /// The supervisor can settle cancellation or expiry over any known
    /// process outcome. A withheld prompt can never supply observations.
    pub fn valid(
        recorded: Option<Self>,
        runtime: &Runtime,
        status: &Status,
        observation: &Observation,
        failure: Option<FailureKind>,
        stopped: bool,
    ) -> bool {
        if !observation.valid_research(runtime) {
            return false;
        }

        match runtime.policy() {
            Some(Policy::Direct) => return recorded.is_none(),
            Some(Policy::Checked(_)) => {}
            None => return false,
        }

        let Some(delivery) = recorded else {
            return false;
        };

        if delivery == Self::ModelStarted {
            return failure != Some(FailureKind::Launch);
        }

        if !observation.is_empty() {
            return false;
        }

        let launch = stopped || failure == Some(FailureKind::Launch);

        match delivery {
            Self::LoginUnconfirmed => stopped || failure == Some(FailureKind::Unauthenticated),
            Self::CheckNotStarted | Self::ModelNotStarted => {
                launch && matches!(status, Status::Io(_) | Status::Timeout | Status::Cancelled)
            }
            Self::Paused | Self::Changed => launch && matches!(status, Status::Io(_)),
            Self::Cancelled => stopped && *status == Status::Cancelled,
            Self::Expired => stopped && *status == Status::Timeout,
            Self::ModelStarted => false,
        }
    }

    pub fn audit(self, observation: &Observation) -> String {
        format!(
            "\nDelivery     {self}\nCLI estimate {} USD, billed cost unknown",
            observation.cost()
        )
    }
}
