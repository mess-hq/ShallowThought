//! A completion of the fixed probe has no artifact, evaluation or verdict.
//! Its journal entry can only close this exact one-process healthy dispatch.

use serde::{Deserialize, Serialize};

use super::*;
use crate::experiment::execution::Mode;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Completion {
    pub(super) ticket: Ticket,
    pub(super) group: i32,
    pub(super) exit_code: i32,
}

impl Completion {
    pub(in super::super) fn verify(&self, manifest: &str, groups: &[Vec<i32>]) -> Result<()> {
        if self.ticket.case != Case::Healthy
            || self.exit_code != 0
            || self.group <= 0
            || !matches!(groups, [only] if only == &[self.group])
            || self.ticket.manifest()? != manifest
        {
            return Err(Error::Damaged);
        }

        Ok(())
    }
}

impl Ticket {
    pub(super) fn manifest(&self) -> Result<String> {
        let source = match self.origin {
            Origin::Linux => FIXTURE,
            Origin::Synthetic => "pipe double",
        };

        let limits = Limits {
            wall_ms: (WALL_US / 1000).try_into().unwrap(),
            cpu_ms: (CPU_US / 1000).try_into().unwrap(),
            memory_bytes: self.case.limit().try_into().unwrap(),
            scratch_bytes: SCRATCH.try_into().unwrap(),
            processes: std::num::NonZeroU64::MIN,
            stdout_bytes: OUTPUT.try_into().unwrap(),
            stderr_bytes: OUTPUT.try_into().unwrap(),
        };
        let pins = controls::Pins {
            mode: Mode::Simulated,
            // The fixture and journal protocol are unchanged. The attempt
            // ID in the ticket binds the decision version through the plan.
            runner: "owner-loss-v2".into(),
            toolchain: "rust-test".into(),
            policy: digest(&serde_json::to_vec(self)?),
            build: limits,
            run: limits,
        };
        let evidence = assignment::freeze_as(
            &CONTROLS,
            pins.clone(),
            ("probe", source),
            &self.attempt_id,
            &self.attempt_id,
        )?;
        Ok(evidence.frozen(&pins, source)?)
    }
}
