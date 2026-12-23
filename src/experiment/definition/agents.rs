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
    process::{self, BUDGET},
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

    /// A reviewer-only definition still needs a planner. Never let a
    /// same-named private default silently change the saved profile.
    fn use_saved(&mut self, saved: Option<&Selection>) {
        let Some(saved) = saved else { return };
        self.selected = saved.clone();

        if self.selected.roles.planner.is_some() {
            return;
        }

        let Some(name) = self.env.planner() else {
            return;
        };
        let profile = self.env.agents.get(name);

        if self
            .selected
            .agents
            .get(name)
            .is_some_and(|p| Some(p) != profile)
        {
            return;
        }

        self.selected.roles.planner = Some(name.into());

        if let Some(p) = profile {
            self.selected.agents.insert(name.into(), p.clone());
        }
    }

    fn profile(&self, role: Role) -> Result<(&str, &Profile), Error> {
        let label = role.label();
        let Some(name) = self.selected.roles.name(role) else {
            if let Some(name) = self.env.planner() {
                return Err(invalid(format!(
                    "Default planner {name} conflicts with the saved reviewer. Choose a planner explicitly"
                )));
            }

            return Err(invalid(format!("{label} needs a profile")));
        };
        let profile = self
            .selected
            .agents
            .get(name)
            .ok_or_else(|| invalid(format!("{label} {name} is not in [agents]")))?;
        Ok((name, profile))
    }

    pub fn operator(&self, role: Role, path: &OsStr) -> Result<(&str, Operator, String), Error> {
        let (name, profile) = self.profile(role)?;
        let (operator, identity) = self.resolve(profile, path).map_err(|why| {
            invalid(format!(
                "{} {name} · {} · {why}",
                role.label(),
                profile.provider.info().label
            ))
        })?;
        Ok((name, operator, identity))
    }

    /// Capture login context only on the client. The owner checks the
    /// submitted launch against operator() without consulting its own HOME.
    pub fn launch(&self, role: Role, path: &OsStr) -> Result<Launch, Error> {
        let (name, profile) = self.profile(role)?;
        let (_, op, _) = self.operator(role, path)?;
        Launch::new(profile.provider, op, Some(self.seconds()))
            .map_err(|e| invalid(format!("{} {name} · {e}", role.label())))
    }

    pub fn ready(&self, role: Role, path: &OsStr) -> Result<(), Error> {
        self.launch(role, path).map(|_| ())
    }

    fn needs_planner(&self, need: Need) -> bool {
        self.selected.roles.name(need.first()).is_none() && self.env.planner().is_none()
    }

    pub fn resolve_single(&mut self, need: Need, path: &OsStr) -> Result<(), Error> {
        if !self.needs_planner(need) {
            return Ok(());
        }

        let mut names = self.choices(path).into_keys();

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
            self.resolve(profile, path).is_ok_and(|(op, _)| {
                Launch::new(profile.provider, op, Some(self.seconds())).is_ok()
            })
        });
        choices
    }

    fn resolve(&self, profile: &Profile, path: &OsStr) -> Result<(Operator, String), &'static str> {
        let (cli, identity) = self
            .env
            .installation(profile)?
            .resolve(path)
            .ok_or("configured executable unavailable")?;
        Ok((profile.bind(&cli)?, identity))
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
