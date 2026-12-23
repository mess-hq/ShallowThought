//! Role selection without terminal or launch side effects. The private
//! environment owns the CLI. A draft owns only its selected profiles.

mod edit;
mod storage;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Environment, environment::FILE, valid_name};
use crate::experiment::{
    Error,
    process::BUDGET,
    service::{self, HomeAccess},
    worker::{Launch, Operator, Profile},
};

pub(in crate::experiment) use edit::Conflicts;
pub(in crate::experiment) use storage::{DraftSettings, Scope, Stored};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::experiment) enum Role {
    Planner,
    Reviewer,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Planner => "Planner",
            Self::Reviewer => "Methodology reviewer",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Need {
    Both,
    Planner,
    Reviewer,
}

impl Need {
    pub fn first(self) -> Role {
        match self {
            Self::Reviewer => Role::Reviewer,
            Self::Planner | Self::Both => Role::Planner,
        }
    }

    pub fn roles(self) -> &'static [Role] {
        match self {
            Self::Both => &[Role::Planner, Role::Reviewer],
            Self::Planner => &[Role::Planner],
            Self::Reviewer => &[Role::Reviewer],
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Roles {
    pub planner: Option<String>,
    /// Absence is a relationship, distinct from an explicit identical name.
    pub methodology_reviewer: Option<String>,
}

impl Roles {
    pub(super) fn valid(&self) -> bool {
        self.planner.as_deref().is_none_or(profile_name)
            && self
                .methodology_reviewer
                .as_deref()
                .is_none_or(profile_name)
    }

    fn name(&self, role: Role) -> Option<&str> {
        let planner = self.planner.as_deref();
        match role {
            Role::Planner => planner,
            Role::Reviewer => self.methodology_reviewer.as_deref().or(planner),
        }
    }

    fn refers(&self, name: &str) -> bool {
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
}

impl Selection {
    pub(super) fn referenced(roles: Roles, catalog: &BTreeMap<String, Profile>) -> Self {
        let agents = catalog
            .iter()
            .filter(|(name, _)| roles.refers(name))
            .map(|(name, profile)| (name.clone(), profile.clone()))
            .collect();
        Self { roles, agents }
    }

    pub fn validate(&self) -> Result<(), Error> {
        if !self.roles.valid()
            || self
                .agents
                .iter()
                .any(|(name, p)| !self.roles.refers(name) || !p.valid())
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

        Ok(())
    }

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

    pub fn initial(home: &Path) -> Option<Self> {
        // A broken or absent operator file must never block question capture.
        let defaults = Preferences::load(home).ok()?.selected;
        defaults.validate().ok()?;
        (!defaults.agents.is_empty()).then_some(defaults)
    }
}

/// The settings editor is also usable without a draft, terminal or database.
/// It reads a single operator file. Reopen it after publishing an edit.
pub(in crate::experiment) struct Preferences {
    file: PathBuf,
    env: Environment,
    hash: String,
    pub selected: Selection,
}

impl Preferences {
    pub fn load(home: &Path) -> Result<Self, Error> {
        let dir =
            service::home_at(home, HomeAccess::Settings)?.ok_or(Error::EnvironmentRequired)?;
        let file = dir.join(FILE);
        let (env, hash) = Environment::read(&file)?;
        let selected = env.defaults();
        Ok(Self {
            file,
            env,
            hash,
            selected,
        })
    }

    fn profile(&self, role: Role) -> Result<(&str, &Profile), Error> {
        let label = role.label();
        let name = self
            .selected
            .roles
            .name(role)
            .ok_or_else(|| invalid(format!("{label} needs a profile")))?;
        let profile = self
            .selected
            .agents
            .get(name)
            .ok_or_else(|| invalid(format!("{label} {name} is not in [agents]")))?;
        Ok((name, profile))
    }

    pub fn operator(&self, role: Role) -> Result<(&str, Operator), Error> {
        let (name, profile) = self.profile(role)?;
        let op = self.env.bind(profile).map_err(|why| {
            invalid(format!(
                "{} {name} · {} · {why}",
                role.label(),
                profile.provider.info().label
            ))
        })?;
        Ok((name, op))
    }

    /// Capture login context only on the client. The owner checks the
    /// submitted launch against operator() without consulting its own HOME.
    pub fn launch(&self, role: Role) -> Result<Launch, Error> {
        let (name, profile) = self.profile(role)?;
        let (_, op) = self.operator(role)?;
        Launch::new(profile.provider, op, Some(self.seconds()))
            .map_err(|e| invalid(format!("{} {name} · {e}", role.label())))
    }

    pub fn ready(&self, role: Role, path: &OsStr) -> Result<(), Error> {
        self.launch(role)?;
        let (name, profile) = self.profile(role)?;

        if !self.installed(profile, path) {
            return Err(invalid(format!(
                "{} {name} · configured executable unavailable",
                role.label()
            )));
        }

        Ok(())
    }

    fn resolve_single(&mut self, path: &OsStr) -> Result<(), Error> {
        if self.selected.roles.planner.is_some() {
            return Ok(());
        }

        let mut names = self
            .available()
            .into_iter()
            .filter(|(_, profile)| self.installed(profile, path))
            .map(|(name, _)| name);

        if let Some(name) = names.next()
            && names.next().is_none()
        {
            self.choose(Role::Planner, Some(name))?;
        }

        Ok(())
    }

    pub fn choices(&self, path: &OsStr) -> BTreeMap<String, Profile> {
        let mut choices = self.available();
        choices.retain(|_, profile| {
            self.installed(profile, path)
                && self
                    .env
                    .bind(profile)
                    .is_ok_and(|op| Launch::new(profile.provider, op, Some(self.seconds())).is_ok())
        });
        choices
    }

    fn installed(&self, profile: &Profile, path: &OsStr) -> bool {
        self.env
            .providers
            .get(&profile.provider)
            .is_some_and(|cli| cli.available(path))
    }

    fn available(&self) -> BTreeMap<String, Profile> {
        let mut available = self.env.agents.clone();
        // The saved meaning of a name wins, even if it has become unavailable.
        available.extend(self.selected.agents.clone());
        available.retain(|_, profile| self.env.bind(profile).is_ok());
        available
    }

    pub fn choose(&mut self, role: Role, name: Option<String>) -> Result<(), Error> {
        let available = self.available();

        if name.as_ref().is_some_and(|n| !available.contains_key(n)) {
            return Err(invalid("the selected profile is unavailable"));
        }

        match role {
            Role::Planner if name.is_none() => return Err(invalid("choose a planner")),
            Role::Planner => self.selected.roles.planner = name,
            Role::Reviewer => self.selected.roles.methodology_reviewer = name,
        }

        self.selected.agents.extend(available);
        self.selected
            .agents
            .retain(|n, _| self.selected.roles.refers(n));
        Ok(())
    }

    pub fn restore(&mut self) {
        self.selected = self.env.defaults();
    }

    pub fn digest(&self) -> &str {
        &self.hash
    }

    pub fn seconds(&self) -> u64 {
        self.env.max_elapsed_seconds.unwrap_or(BUDGET.as_secs())
    }
}

pub(in crate::experiment) fn profile_name(name: &str) -> bool {
    valid_name(name) && !matches!(name, "scripted-ordered" | "scripted-sorted")
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

#[cfg(test)]
mod tests;
