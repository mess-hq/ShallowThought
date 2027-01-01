//! The portable part of a draft's agent settings, shared by exports,
//! private storage and every preview.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Error, Need, Pool, Preferences, Role, invalid, profile_name};
use crate::experiment::{process, worker::Profile};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Roles {
    pub planner: Option<String>,
    /// Absence is a relationship, distinct from an explicit identical name.
    pub methodology_reviewer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research_pool: Option<String>,
}

impl Roles {
    pub fn valid(&self) -> bool {
        self.planner.as_deref().is_none_or(profile_name)
            && self
                .methodology_reviewer
                .as_deref()
                .is_none_or(profile_name)
            && self.research_pool.as_deref().is_none_or(profile_name)
    }

    pub(super) fn name(&self, role: Role) -> Option<&str> {
        let planner = self.planner.as_deref();
        match role {
            Role::Planner => planner,
            Role::Reviewer => self.methodology_reviewer.as_deref().or(planner),
        }
    }

    pub(super) fn refers(&self, name: &str) -> bool {
        self.planner.as_deref() == Some(name) || self.methodology_reviewer.as_deref() == Some(name)
    }
}

/// The complete portable part of a draft. Nothing here can select a command,
/// a login, a sandbox, a timeout or an arbitrary command-line argument.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Selection {
    pub roles: Roles,
    pub agents: BTreeMap<String, Profile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pools: BTreeMap<String, Pool>,
}

impl Selection {
    /// Drop every profile that neither a role nor the chosen pool names.
    pub fn prune(&mut self) {
        let mut agents = std::mem::take(&mut self.agents);
        agents.retain(|name, _| self.uses(name));
        self.agents = agents;
    }

    pub fn validate(&self) -> Result<(), Error> {
        if !self.roles.valid()
            || self
                .agents
                .iter()
                .any(|(name, p)| !self.uses(name) || !p.valid())
            || self
                .roles
                .planner
                .iter()
                .chain(&self.roles.methodology_reviewer)
                .any(|n| !self.agents.contains_key(n))
        {
            return Err(invalid(
                "save only named, referenced agent profiles with supported models and options",
            ));
        }

        self.check_pool()
    }

    #[cfg(test)]
    pub fn describe(&self, role: Role) -> String {
        let follows = role == Role::Reviewer && self.roles.methodology_reviewer.is_none();

        let target = match self.roles.name(role) {
            Some(name) => match self.agents.get(name) {
                Some(p) => format!("{name} · {}", p.describe()),
                None => format!("{name} · unavailable"),
            },
            None => "not selected".into(),
        };

        let relation = if follows { " (same as planner)" } else { "" };
        format!("{:<21} {target}{relation}", role.label())
    }

    /// The chosen pool. A selection holds no other.
    pub fn pool(&self) -> Option<(&str, &Pool)> {
        let name = self.roles.research_pool.as_deref()?;
        Some((name, self.pools.get(name)?))
    }

    pub(super) fn uses(&self, name: &str) -> bool {
        self.roles.refers(name)
            || self
                .pool()
                .is_some_and(|(_, pool)| pool.agents.iter().any(|n| n == name))
    }

    pub(super) fn check_pool(&self) -> Result<(), Error> {
        let chosen = self.roles.research_pool.as_deref();

        if self.pools.keys().map(String::as_str).ne(chosen) {
            return Err(invalid("save only the chosen research pool"));
        }

        if let Some((name, pool)) = self.pool() {
            pool.check(&self.agents)
                .map_err(|why| invalid(format!("research pool {name}: {why}")))?;
        }

        Ok(())
    }

    #[cfg(test)]
    pub fn describe_pool(&self) -> String {
        let target = self.pool().map_or("not selected".into(), |(name, pool)| {
            format!("{name} · {}", pool.describe())
        });
        format!("{:<21} {target}", "Research pool")
    }

    /// Capture and export share the request preview's choice. Unavailable
    /// operator settings must never prevent a question or a saved copy.
    pub fn initial(home: &Path, saved: Option<&Self>) -> Option<Self> {
        if saved.is_some_and(|s| s.roles.planner.is_some()) {
            return saved.cloned();
        }

        let Ok(mut preview) = Preferences::load(home) else {
            return saved.cloned();
        };
        preview.use_saved(saved);

        if preview
            .resolve_single(Need::Both, &process::search_path())
            .is_err()
            || preview.selected.validate().is_err()
            || preview.selected.agents.is_empty()
        {
            return saved.cloned();
        }

        Some(preview.selected)
    }
}
