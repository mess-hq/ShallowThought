//! Edit the complete private catalog in memory. A draft's selection drops
//! what it does not use, so a spare profile could never be saved from one.
//!
//! Nothing here asks a question, runs a program or decides on its own. The
//! caller shows [`Setup::changes`] and publishes only what was confirmed.

mod changes;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use clap::ValueEnum;

use super::edit::rewrite;
use super::{
    Cost, Environment, Error, Listed, Need, Original, Pool, Preferences, Role, invalid,
    profile_name,
};
use crate::experiment::{
    process::{self, BUDGET},
    worker::{Installation, Profile, Provider, Setting},
};

/// Whether a provider's configured CLI can be found. Its declared version,
/// login and models stay unchecked.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Status {
    Unconfigured,
    Found { executable: String, version: String },
    Missing { executable: String },
}

#[derive(Clone)]
pub(in crate::experiment) struct Setup {
    original: Original,
    before: Environment,
    after: Environment,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Keep catalogue edits and the conflict-checked Settings writer available to desktop clients"
    )
)]
impl Setup {
    /// Whether there are no private settings at all, rather than bad ones.
    pub fn absent(home: &Path) -> Result<bool, Error> {
        Original::absent(home)
    }

    pub fn open(home: &Path) -> Result<Self, Error> {
        let (original, before) = Original::open(home)?;
        Ok(Self {
            original,
            after: before.clone(),
            before,
        })
    }

    pub fn file(&self) -> &Path {
        self.original.file()
    }

    pub fn exists(&self) -> bool {
        self.original.exists()
    }

    pub fn same_source(&self, other: &Self) -> bool {
        self.original.digest() == other.original.digest()
    }

    pub fn declared(&self, provider: Provider) -> Option<&Installation> {
        self.after.providers.get(&provider)
    }

    pub fn worker(&self) -> Option<&str> {
        self.after.campaign_worker()
    }

    /// Every registered CLI on PATH, grouped by provider in search order.
    pub fn discover(path: &OsStr) -> Result<Vec<(Provider, String)>, Error> {
        process::search_dirs(path)?;
        Ok(Self::providers()
            .iter()
            .flat_map(|&provider| {
                Installation::candidates(provider.info().name, path)
                    .into_iter()
                    .map(move |file| (provider, file))
            })
            .collect())
    }

    /// Whether an entered path is absolute and names a file to execute.
    pub fn runnable(file: &str) -> bool {
        Path::new(file).is_absolute()
            && Installation::declared(Provider::Codex, file, "")
                .resolve(OsStr::new(""))
                .is_some()
    }

    pub fn providers() -> &'static [Provider] {
        Provider::value_variants()
    }

    pub fn status(&self, provider: Provider, path: &OsStr) -> Status {
        let Some(cli) = self.after.providers.get(&provider) else {
            return Status::Unconfigured;
        };

        match cli.resolve(path) {
            Some((found, _)) => Status::Found {
                executable: found.executable,
                version: found.cli_version,
            },
            None => Status::Missing {
                executable: cli.executable.clone(),
            },
        }
    }

    pub fn install(
        &mut self,
        provider: Provider,
        executable: &str,
        version: &str,
    ) -> Result<(), Error> {
        let cli = Installation::declared(provider, executable, version);

        if !cli.valid(provider) {
            return Err(invalid(provider.info().version_help));
        }

        self.after.providers.insert(provider, cli);
        Ok(())
    }

    pub fn names(&self) -> Vec<String> {
        self.after.agents.keys().cloned().collect()
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.after.profile(name)
    }

    /// Profiles that a preview could offer as things stand.
    pub fn usable(&self, path: &OsStr) -> Vec<String> {
        self.preferences().choices(path).into_keys().collect()
    }

    /// Returns the name to use. An identical assignment keeps the name it
    /// has, because a second one would look like another agent.
    pub fn add(
        &mut self,
        profile: Profile,
        pinned: &BTreeMap<String, Profile>,
    ) -> Result<String, Error> {
        if !profile.valid() {
            return Err(invalid("That is not a model ID this CLI accepts"));
        }

        let existing = self.after.agents.iter().find(|(_, l)| l.profile == profile);

        if let Some((name, _)) = existing {
            return Ok(name.clone());
        }

        let name = self.suggest(&profile, pinned)?;
        self.after.agents.insert(name.clone(), profile.into());
        Ok(name)
    }

    // The draft that led here may already use a name for another model.
    fn suggest(
        &self,
        profile: &Profile,
        pinned: &BTreeMap<String, Profile>,
    ) -> Result<String, Error> {
        let free = |name: &String| {
            self.unused(name) && pinned.get(name).is_none_or(|other| other == profile)
        };

        let same = pinned.iter().find(|(_, other)| *other == profile);

        if let Some((name, _)) = same.filter(|(name, _)| free(name)) {
            return Ok(name.clone());
        }

        let provider = profile.provider.info().name;
        let model = profile.model.to_ascii_lowercase();
        let family = model.rsplit(['-', '.', '_']).find(|word| {
            word.len() <= 24
                && !["gpt", provider].contains(word)
                && word.bytes().all(|b| b.is_ascii_lowercase())
                && !word.is_empty()
        });
        let base = family.map_or(provider.into(), |family| format!("{provider}-{family}"));

        // Unresolved assignments can reserve names outside both catalogs.
        let reserved = [
            self.after.campaign_worker(),
            self.planner(),
            self.reviewer(),
        ];
        let occupied = self.after.agents.len() + pinned.len() + reserved.iter().flatten().count();
        std::iter::once(base.clone())
            .chain((2..=occupied + 1).map(|n| format!("{base}-{n}")))
            .find(free)
            .ok_or_else(|| invalid("choose a profile name"))
    }

    // A role or worker can name a profile that does not exist. Adding one
    // under that name would give it a meaning nobody chose.
    fn unused(&self, name: &str) -> bool {
        profile_name(name) && !self.after.agents.contains_key(name) && self.users(name).is_empty()
    }

    /// Only a name that has never been saved can change. Drafts, copies and
    /// campaigns may already refer to the others.
    pub fn renamable(&self, name: &str) -> bool {
        !self.before.agents.contains_key(name)
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), Error> {
        if old == new {
            return Ok(());
        }

        if !self.renamable(old) || !self.unused(new) {
            return Err(invalid(
                "use an unused name of lowercase letters, digits, - or _",
            ));
        }

        let Some(listed) = self.after.agents.remove(old) else {
            return Err(unknown(old));
        };
        self.after.agents.insert(new.into(), listed);

        let roles = &mut self.after.roles;
        let members = self.after.pools.values_mut().flat_map(|p| &mut p.agents);

        for name in [&mut roles.planner, &mut roles.methodology_reviewer]
            .into_iter()
            .flatten()
            .chain(members)
            .filter(|name| *name == old)
        {
            *name = new.into();
        }

        Ok(())
    }

    /// Give a name another model or other options. Its rating and note were
    /// written for the old assignment, so they go.
    pub fn reassign(&mut self, name: &str, profile: Profile) -> Result<(), Error> {
        if !profile.valid() {
            return Err(refused(&profile));
        }

        self.revise(name, |listed| {
            if listed.profile != profile {
                *listed = profile.into();
            }
        })
    }

    /// The options that this profile's exact model takes.
    pub fn settings(&self, name: &str) -> Vec<&'static Setting> {
        self.profile(name)
            .map(|profile| profile.settings().collect())
            .unwrap_or_default()
    }

    pub fn rate(&mut self, name: &str, cost: Cost) -> Result<(), Error> {
        self.revise(name, |listed| listed.note.cost = cost)
    }

    pub fn note(&mut self, name: &str, text: Option<&str>) -> Result<(), Error> {
        self.revise(name, |listed| {
            listed.note.description = text.map(str::to_owned);
        })
    }

    // Check the whole catalog, since a pool can hold this profile as well.
    fn revise(&mut self, name: &str, edit: impl FnOnce(&mut Listed)) -> Result<(), Error> {
        let mut next = self.after.clone();
        edit(next.agents.get_mut(name).ok_or_else(|| unknown(name))?);
        self.adopt(next)
    }

    fn adopt(&mut self, next: Environment) -> Result<(), Error> {
        next.check(self.file())?;
        self.after = next;
        Ok(())
    }

    pub fn planner(&self) -> Option<&str> {
        self.after.planner()
    }

    /// The pinned reviewer. Without one, the planner's profile reviews too.
    pub fn reviewer(&self) -> Option<&str> {
        self.after.roles.methodology_reviewer.as_deref()
    }

    pub fn choose(&mut self, role: Role, name: Option<&str>) -> Result<(), Error> {
        if let Some(name) = name
            && self.profile(name).is_none()
        {
            return Err(unknown(name));
        }

        // Returning to an inherited planner must restore the relationship too.
        match role {
            Role::Planner if name.is_none() => return Err(invalid("choose a planner")),
            Role::Planner if name == self.before.planner() => {
                self.after
                    .roles
                    .planner
                    .clone_from(&self.before.roles.planner);
            }
            Role::Planner => self.after.roles.planner = name.map(str::to_owned),
            Role::Reviewer => self.after.roles.methodology_reviewer = name.map(str::to_owned),
        }

        Ok(())
    }

    pub fn seconds(&self) -> u64 {
        self.after.max_elapsed_seconds.unwrap_or(BUDGET.as_secs())
    }

    pub fn limit(&mut self, seconds: u64) -> Result<(), Error> {
        if seconds == self.seconds() {
            return Ok(());
        }

        let mut next = self.after.clone();
        next.max_elapsed_seconds = match self.before.max_elapsed_seconds {
            None if seconds == BUDGET.as_secs() => None,
            _ => Some(seconds),
        };
        self.adopt(next)
    }

    pub fn pools(&self) -> &BTreeMap<String, Pool> {
        &self.after.pools
    }

    pub fn active_pool(&self) -> Option<&str> {
        self.after.research_pool()
    }

    /// Save a pool and make it the one `perspectives` offers.
    pub fn activate(&mut self, name: &str, pool: Pool) -> Result<(), Error> {
        let mut next = self.after.clone();
        next.pools.insert(name.into(), pool);

        if next.research_pool() != Some(name) {
            next.roles.research_pool = Some(name.into());
        }

        self.adopt(next)
    }

    /// What would prevent planning with these defaults.
    pub fn blocker(&self, path: &OsStr) -> Option<String> {
        let mut preview = self.preferences();
        preview
            .resolve_single(Need::Both, path)
            .and_then(|()| process::search_dirs(path).map(drop).map_err(Error::from))
            .and_then(|()| preview.ready(Role::Planner, path))
            .and_then(|()| preview.ready(Role::Reviewer, path))
            .err()
            .map(|e| e.to_string())
    }

    pub fn preferences(&self) -> Preferences {
        Preferences::over(self.original.clone(), self.after.clone())
    }

    /// The exact text a save would publish now.
    pub fn text(&self) -> Result<String, Error> {
        rewrite(
            &self.original.text()?,
            &self.before,
            &self.after,
            self.file(),
        )
    }

    /// Returns whether the file changed. An unchanged one is not touched.
    pub fn save(&self) -> Result<bool, Error> {
        self.save_checked(None, || Ok(()))
    }

    /// Run the caller's last installation check under the same publication
    /// lock as the original-file comparison. Only acquisition is timed.
    /// An unchanged save publishes nothing and needs no lock.
    pub fn save_checked(
        &self,
        lock_wait: Option<Duration>,
        check: impl FnOnce() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        if self.before == self.after {
            self.original.text()?;
            return Ok(false);
        }

        self.original
            .publish_checked(&self.text()?, lock_wait, check)
    }
}

/// An option can block an otherwise usable model. Clearing it is a choice
/// for the person who set it, so say how and change nothing.
fn refused(profile: &Profile) -> Error {
    let Some((setting, value)) = profile.conflict() else {
        return invalid("check the exact model ID and the options its CLI supports");
    };
    invalid(format!(
        "{} is not confirmed for {} {value}. Clear the {} option before changing the model",
        profile.model,
        setting.label.to_ascii_lowercase(),
        setting.key
    ))
}

fn unknown(name: &str) -> Error {
    invalid(format!("{name} is not in [agents]"))
}
