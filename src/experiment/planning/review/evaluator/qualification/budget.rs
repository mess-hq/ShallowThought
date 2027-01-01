//! Per-trial output fit and the full scope of one grant.

use super::{Obstacle, Pins};
use crate::experiment::execution::STREAM_CAP;
use serde::{Deserialize, Serialize};

/// The pinned allowance stays in the assignment. Only the smaller of the
/// run allowance and the record reader's ceiling is available to each trial.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Stdout {
    pub rule: String,
    pub required: u64,
    pub effective: u64,
    pub maximum: u64,
}

impl Stdout {
    pub(in super::super) fn fit(
        required: Option<u64>,
        pins: &Pins,
        trials: usize,
    ) -> std::result::Result<Self, Obstacle> {
        let required = required.ok_or(Obstacle::Sizing)?;
        let effective = pins.run.stdout_bytes.get().min(STREAM_CAP);

        if effective < required {
            return Err(Obstacle::Output {
                required,
                effective,
                shortfall: required - effective,
            });
        }

        let trials = u64::try_from(trials).map_err(|_| Obstacle::Sizing)?;
        Ok(Self {
            rule: "compact-json-lf-v1".into(),
            required,
            effective,
            maximum: effective.checked_mul(trials).ok_or(Obstacle::Sizing)?,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Budget {
    pub builds: usize,
    pub trials: usize,
    // Spent v1 and v2 grants have no sizing terms. Preserve their hashes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<Stdout>,
    pub model_calls: usize,
    pub project_operations: usize,
    /// Absolute on the injected clock. The time spent on consent counts.
    pub deadline_ms: u64,
    pub retries: usize,
}
