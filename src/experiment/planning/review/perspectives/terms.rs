//! What one round may do. The client previews these terms, and the owner
//! derives them again before admission and before each launch.

use std::collections::BTreeMap;
use std::ffi::OsStr;

use serde::{Deserialize, Serialize};

use super::super::{Error, invalid};
use crate::experiment::{
    definition::agents::{Cost, DraftSettings, Seat},
    planning::{hash, settings::Recipient, sha256},
    process,
    worker::Launch,
};

/// Bounds the retained replies as well as the calls.
pub(super) const MAX_AGENTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Assignment {
    pub recipient: Recipient,
    /// The operator's rating when the round was authorized.
    pub cost: Cost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Terms {
    pub pool: String,
    pub assignments: Vec<Assignment>,
    /// The roster is the hard limit. Each agent gets one model call.
    pub calls: usize,
    pub parallel: usize,
    pub seconds: u64,
    pub environment_sha256: String,
}

impl Terms {
    /// Keep the pool's order and refuse, never shrink, a requested group.
    pub fn bind(
        settings: &DraftSettings,
        names: &[&str],
        launches: &[Launch],
        path: &OsStr,
    ) -> Result<Self, Error> {
        process::search_dirs(path).map_err(|_| changed())?;
        let preferences = &settings.preferences;
        let (pool, listed) = preferences.selected.pool().ok_or_else(changed)?;
        let mut order = listed.agents.iter();

        if names.is_empty()
            || names.len() > MAX_AGENTS
            || names.len() != launches.len()
            || !names.iter().all(|name| order.any(|n| n == name))
        {
            return Err(invalid(&format!(
                "choose 1–{MAX_AGENTS} different agents from the pool"
            )));
        }

        let assignments = names
            .iter()
            .zip(launches)
            .map(|(name, launch)| {
                Ok(Assignment {
                    recipient: Recipient::bind(settings, Seat::Research(name), launch, path)?,
                    cost: preferences.cost(name),
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let limit = preferences.parallel().map_or(1, |n| n as usize);
        Ok(Self {
            pool: pool.into(),
            calls: assignments.len(),
            parallel: limit.min(assignments.len()),
            assignments,
            seconds: preferences.seconds(),
            environment_sha256: preferences.digest().into(),
        })
    }

    pub fn names(&self) -> Vec<&str> {
        self.assignments
            .iter()
            .map(|a| a.recipient.profile.as_str())
            .collect()
    }

    pub fn consistent(&self) -> bool {
        let mut seen = BTreeMap::new();
        (1..=MAX_AGENTS).contains(&self.assignments.len())
            && self.calls == self.assignments.len()
            && (1..=self.calls).contains(&self.parallel)
            && self.seconds > 0
            && sha256(&self.environment_sha256)
            && self.assignments.iter().all(|a| {
                let recipient = &a.recipient;
                recipient.valid()
                    && hash(&recipient.runtime).is_ok_and(|key| seen.insert(key, ()).is_none())
                    && self
                        .assignments
                        .iter()
                        .filter(|b| b.recipient.profile == recipient.profile)
                        .count()
                        == 1
            })
    }

    /// Every rating that occurs, from low to unknown. A missing rating is
    /// a number of calls to think about, not an absence of cost.
    pub fn exposure(&self) -> String {
        let mut counts = BTreeMap::<Cost, usize>::new();

        for assignment in &self.assignments {
            *counts.entry(assignment.cost).or_default() += 1;
        }

        counts
            .into_iter()
            .map(|(cost, n)| {
                let calls = if n == 1 { "call" } else { "calls" };
                match cost {
                    Cost::Unknown => format!("{n} {calls} with unknown cost rating"),
                    rated => format!("{n} {}-cost {calls}", rated.name()),
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

pub(super) fn changed() -> Error {
    invalid("settings, pool, ratings or preview changed. Request a fresh preview")
}
