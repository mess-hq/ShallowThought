//! Agent selection without terminal or launch side effects. The private
//! environment owns the CLI. A draft owns only its selected profiles.

mod edit;
mod file;
mod pools;
mod selection;
mod setup;
mod storage;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;

use super::{Environment, environment::FILE, valid_name};
use crate::experiment::{
    Error,
    process::BUDGET,
    worker::{Launch, Operator, Profile},
};

pub(in crate::experiment) use edit::Conflicts;
pub(in crate::experiment) use pools::{Cost, Listed, Pool};
pub(in crate::experiment) use selection::{Roles, Selection};
pub(in crate::experiment) use setup::Setup;
#[allow(unused_imports, reason = "Shared with the desktop Settings client")]
pub(in crate::experiment) use setup::Status;
#[cfg(test)]
pub(in crate::experiment) use storage::Scope;
pub(in crate::experiment) use storage::{DraftSettings, Stored};

use file::Original;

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

/// Who receives a request. A research agent is named by the chosen pool.
#[derive(Clone, Copy, Debug)]
pub(in crate::experiment) enum Seat<'a> {
    Role(Role),
    Research(&'a str),
    ControlReview(&'a str),
}

impl Seat<'_> {
    fn label(self) -> &'static str {
        match self {
            Self::Role(role) => role.label(),
            Self::Research(_) => "Research agent",
            Self::ControlReview(_) => "Independent control reviewer",
        }
    }
}

impl From<Role> for Seat<'_> {
    fn from(role: Role) -> Self {
        Self::Role(role)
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
        self.roles()[0]
    }

    /// In disclosure order. Every planning operation needs at least one role.
    pub fn roles(self) -> &'static [Role] {
        match self {
            Self::Both => &[Role::Planner, Role::Reviewer],
            Self::Planner => &[Role::Planner],
            Self::Reviewer => &[Role::Reviewer],
        }
    }
}

/// The settings editor is also usable without a draft, terminal or database.
/// It reads a single operator file. Reopen it after publishing an edit.
pub(in crate::experiment) struct Preferences {
    original: Original,
    env: Environment,
    pub selected: Selection,
}

impl Preferences {
    pub fn load(home: &Path) -> Result<Self, Error> {
        let (original, env) = Original::load(home)?;
        Ok(Self::over(original, env))
    }

    fn over(original: Original, env: Environment) -> Self {
        let selected = env.defaults();
        Self {
            original,
            env,
            selected,
        }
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
        let profile = self.env.profile(name);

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

    fn seated<'a>(&'a self, seat: Seat<'a>) -> Result<(&'a str, &'a Profile), Error> {
        let name = match seat {
            Seat::Role(role) => return self.profile(role),
            Seat::Research(name) => name,
            Seat::ControlReview(name) => {
                // This single disclosure never changes a draft assignment.
                let profile = self
                    .selected
                    .agents
                    .get(name)
                    .or_else(|| self.env.profile(name))
                    .ok_or_else(|| invalid("the selected control reviewer is unavailable"))?;
                return Ok((name, profile));
            }
        };

        let listed = self
            .selected
            .pool()
            .is_some_and(|(_, pool)| pool.agents.iter().any(|n| n == name));
        let profile = self.selected.agents.get(name).filter(|_| listed);
        Ok((
            name,
            profile.ok_or_else(|| invalid(format!("{name} is not in the chosen pool")))?,
        ))
    }

    pub fn operator<'a>(
        &'a self,
        seat: impl Into<Seat<'a>>,
        path: &OsStr,
    ) -> Result<(&'a str, Operator, String), Error> {
        let seat = seat.into();
        let (name, profile) = self.seated(seat)?;
        let (operator, identity) = self.resolve(profile, path).map_err(|why| {
            invalid(format!(
                "{} {name} · {} · {why}",
                seat.label(),
                profile.provider.info().label
            ))
        })?;
        Ok((name, operator, identity))
    }

    /// Capture login context only on the client. The owner checks the
    /// submitted launch against operator() without consulting its own HOME.
    pub fn launch<'a>(&'a self, seat: impl Into<Seat<'a>>, path: &OsStr) -> Result<Launch, Error> {
        let seat = seat.into();
        let (name, profile) = self.seated(seat)?;
        let (_, op, _) = self.operator(seat, path)?;
        Launch::new(profile.provider, op, Some(self.seconds()))
            .map_err(|e| invalid(format!("{} {name} · {e}", seat.label())))
    }

    pub fn ready<'a>(&'a self, seat: impl Into<Seat<'a>>, path: &OsStr) -> Result<(), Error> {
        self.launch(seat, path).map(|_| ())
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

    pub fn has_profiles(&self) -> bool {
        !self.env.agents.is_empty() || !self.selected.agents.is_empty()
    }

    fn resolve(&self, profile: &Profile, path: &OsStr) -> Result<(Operator, String), &'static str> {
        let (cli, identity) = self
            .env
            .installation(profile)?
            .resolve(path)
            .ok_or("configured executable unavailable")?;
        Ok((profile.bind(&cli)?, identity))
    }

    // The saved meaning of a name wins, even if it has become unavailable.
    fn known(&self) -> BTreeMap<String, Profile> {
        let mut known = self.env.profiles();
        known.extend(self.selected.agents.clone());
        known
    }

    fn available(&self) -> BTreeMap<String, Profile> {
        let mut available = self.known();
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
        self.selected.prune();
        Ok(())
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Draft preference editing is exercised by the offline client"
        )
    )]
    pub fn restore(&mut self) {
        self.selected = self.env.defaults();
    }

    pub fn digest(&self) -> &str {
        self.original.digest()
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
