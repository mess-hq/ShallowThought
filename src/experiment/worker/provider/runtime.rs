//! Portable settings and capabilities retained for evidence replay.

use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::echo;
use super::{Policy, Provider, claude, codex};
use crate::experiment::worker::MAX_ATTEMPTS;

/// Campaign eligibility is narrower than implementing a structured reply.
/// A new live adapter has to opt in separately from its launch policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Research {
    Codex,
    Portable,
}

pub(in crate::experiment) struct Live<'a> {
    pub provider: Provider,
    pub cli_version: &'a str,
    pub model: &'a str,
    /// Absent from history that is readable but must never launch again.
    pub policy: Option<Policy>,
}

impl Live<'_> {
    /// The login to approve, with the check that its policy adds.
    pub fn login(&self) -> String {
        let login = self.provider.info().login;

        match self.policy.and_then(Policy::check) {
            Some(check) => format!("{login} and {}", check.condition),
            None => login.into(),
        }
    }
}

// The tag and order of fields participate in the assignment ID. The v3
// fixtures and v4 Codex use their original keys. New live runtimes share
// the v5 "provider" field. Empty struct variants reject unexpected keys.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(tag = "runtime", rename_all = "kebab-case", deny_unknown_fields)]
pub(in crate::experiment) enum Runtime {
    ScriptedOrdered {},
    ScriptedSorted {},
    Codex {
        codex: codex::Settings,
    },
    Claude {
        provider: claude::Settings,
    },
    #[cfg(test)]
    Echo {
        provider: echo::Settings,
    },
}

impl Runtime {
    pub fn live(&self) -> Option<Live<'_>> {
        Some(match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => return None,
            Self::Codex { codex: s } => Live {
                provider: Provider::Codex,
                cli_version: &s.cli_version,
                model: &s.model,
                policy: Some(codex::LAUNCH),
            },
            Self::Claude { provider: s } => Live {
                provider: Provider::Claude,
                cli_version: &s.cli_version,
                model: &s.model,
                policy: s.launch(),
            },
            #[cfg(test)]
            Self::Echo { provider: s } => Live {
                provider: Provider::Echo,
                cli_version: "1.0.0",
                model: &s.model,
                policy: Some(echo::LAUNCH),
            },
        })
    }

    /// When a prompt can leave, from the recorded settings alone. Scripted
    /// workers have no prompt. Without a policy no grant can be accepted.
    pub fn policy(&self) -> Option<Policy> {
        self.live()?.policy
    }

    pub fn research(&self) -> Option<Research> {
        if !self.valid() {
            return None;
        }

        match (self, self.policy()?) {
            (Self::Codex { .. }, Policy::Direct) => Some(Research::Codex),
            (Self::Claude { .. }, Policy::Checked(_)) => Some(Research::Portable),
            _ => None,
        }
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => true,
            Self::Codex { codex } => codex.valid(),
            Self::Claude { provider } => provider.valid(),
            #[cfg(test)]
            Self::Echo { provider } => provider.valid(),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::ScriptedOrdered {} => "scripted-ordered",
            Self::ScriptedSorted {} => "scripted-sorted",
            Self::Codex { .. } => Provider::Codex.info().name,
            Self::Claude { .. } => Provider::Claude.info().name,
            #[cfg(test)]
            Self::Echo { .. } => Provider::Echo.info().name,
        }
    }

    pub fn legacy_planner(&self) -> bool {
        matches!(self, Self::Codex { codex } if codex.reasoning_effort.is_none())
    }

    pub fn description(&self) -> String {
        let Some(live) = self.live() else {
            return self.name().to_owned();
        };

        let effort = match self {
            Self::Codex { codex } => codex.reasoning_effort,
            _ => None,
        };

        live.provider.describe(live.model, effort)
    }

    pub fn attempts(&self) -> usize {
        if self.live().is_some() {
            1
        } else {
            MAX_ATTEMPTS
        }
    }

    pub fn evidence_version(&self) -> u32 {
        match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => 3,
            Self::Codex { .. } => 4,
            _ => 5,
        }
    }
}
