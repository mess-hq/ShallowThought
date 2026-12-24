//! Operator settings. Choose exactly one source, then parse it strictly.
//!
//! The caller resolves a [`Selected`] source once and passes it on. Nothing
//! that receives one may look for a default, so a running service cannot
//! substitute its own settings for those the caller reviewed.

use super::agents::{Listed, Pool, Roles, Selection, profile_name};
use super::*;
use crate::experiment::process::BUDGET;
use crate::experiment::service;
use crate::experiment::worker::{Installation, Operator, Profile};

pub(super) const FILE: &str = "environment.toml";

/// Where the settings came from. Sources are never merged.
#[derive(Debug)]
pub(crate) enum Selected {
    Explicit(PathBuf),
    Home(PathBuf),
    BuiltIn,
}

impl Selected {
    /// Prefer the caller's file and leave the private home alone. Otherwise
    /// use the default there. Only its absence selects the built-in limits.
    pub(crate) fn resolve(explicit: Option<PathBuf>) -> Result<Self, Error> {
        if let Some(file) = explicit {
            return Ok(Self::Explicit(absolute(file)?));
        }

        let Some(dir) = service::home(service::HomeAccess::Settings)? else {
            return Ok(Self::BuiltIn);
        };

        Self::default_file(dir.join(FILE)).map_err(|e| {
            Error::Invalid(format!(
                "cannot use the default environment ({e}). Correct it or select --environment FILE"
            ))
        })
    }

    fn default_file(file: PathBuf) -> Result<Self, Error> {
        // Inspect the entry itself. Following a dangling link would report
        // it as absent and silently drop the operator's limits.
        match file.symlink_metadata() {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::BuiltIn),
            Err(e) => return Err(invalid(&file, "cannot inspect", e)),
        }

        // Later readers cannot tell a default from an explicit file. Check it
        // here, where the diagnostic can still offer a way around it.
        Environment::read(&file)?.0.runtime(&file)?;
        Ok(Self::Home(file))
    }

    pub(crate) fn path(&self) -> Option<&Path> {
        match self {
            Self::Explicit(file) | Self::Home(file) => Some(file),
            Self::BuiltIn => None,
        }
    }

    /// A label that is safe to share. It never includes the operator's path.
    pub(super) fn source(&self) -> &'static str {
        match self {
            Self::Explicit(_) => "explicit",
            Self::Home(_) => "home",
            Self::BuiltIn => "built-in",
        }
    }

    /// For local text only. JSON and evidence use [`Self::source`].
    pub(super) fn describe(&self) -> String {
        match self.path() {
            Some(file) => format!("Environment  {} {file:?}", self.source()),
            None => format!(
                "Environment  {} defaults, no {FILE} in the private home",
                self.source()
            ),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Environment {
    version: u32,
    pub max_elapsed_seconds: Option<u64>,
    worker: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<Provider, Installation>,
    #[serde(default)]
    pub agents: BTreeMap<String, Listed>,
    #[serde(default)]
    pub pools: BTreeMap<String, Pool>,
    #[serde(default)]
    pub roles: Roles,
}

impl Environment {
    /// What a new private file starts from, as text and as settings.
    pub const EMPTY: &str = "version = 1\n";

    pub fn empty() -> Self {
        Self {
            version: 1,
            max_elapsed_seconds: None,
            worker: None,
            providers: BTreeMap::new(),
            agents: BTreeMap::new(),
            pools: BTreeMap::new(),
            roles: Roles::default(),
        }
    }

    pub fn read(file: &Path) -> Result<(Self, String), Error> {
        let (env, hash) = definition::<Self>(file)?;
        env.check(file)?;
        Ok((env, hash))
    }

    /// An edit applies the same rules before it publishes a file.
    pub fn check(&self, file: &Path) -> Result<(), Error> {
        version(file, self.version)?;

        if self
            .max_elapsed_seconds
            .is_some_and(|s| !(1..=BUDGET.as_secs()).contains(&s))
        {
            return Err(invalid(
                file,
                "max_elapsed_seconds",
                format!("use 1–{} seconds", BUDGET.as_secs()),
            ));
        }

        if !self.roles.valid() || self.worker.as_deref().is_some_and(|n| !valid_name(n)) {
            return Err(invalid(file, "roles", "use lowercase profile names"));
        }

        for (name, listed) in &self.agents {
            if profile_name(name)
                && let Some((setting, value)) = listed.profile.conflict()
            {
                let model = &listed.profile.model;

                let other = if (setting.choices)(model).is_empty() {
                    ""
                } else {
                    " or choose another value"
                };

                return Err(invalid(
                    file,
                    &format!("agents.{name}"),
                    format!(
                        "{} is not confirmed for {} {value}. Remove that option{other}",
                        listed.profile.model, setting.key
                    ),
                ));
            }

            if !profile_name(name) || !listed.valid() {
                return Err(invalid(
                    file,
                    "agents",
                    "check profile names, models, supported options and short one-line descriptions",
                ));
            }
        }

        let profiles = self.profiles();

        for (name, pool) in &self.pools {
            if !profile_name(name) {
                return Err(invalid(file, "pools", "use lowercase pool names"));
            }

            pool.check(&profiles)
                .map_err(|why| invalid(file, &format!("pools.{name}"), why))?;
        }

        if let Some(name) = &self.roles.research_pool
            && !self.pools.contains_key(name)
        {
            return Err(invalid(
                file,
                "roles.research_pool",
                "choose a named pool from [pools]",
            ));
        }

        for (&provider, cli) in &self.providers {
            if !cli.valid(provider) {
                return Err(invalid(
                    file,
                    provider.info().name,
                    "check executable, cli_version and enforced CLI settings",
                ));
            }
        }

        Ok(())
    }

    pub fn profile(&self, name: &str) -> Option<&Profile> {
        self.agents.get(name).map(|listed| &listed.profile)
    }

    pub fn profiles(&self) -> BTreeMap<String, Profile> {
        self.agents
            .iter()
            .map(|(name, listed)| (name.clone(), listed.profile.clone()))
            .collect()
    }

    /// Campaigns run this profile. Planning uses it only without a planner.
    pub fn campaign_worker(&self) -> Option<&str> {
        self.worker.as_deref()
    }

    /// A sole pool needs no setting. Several need a choice.
    pub fn research_pool(&self) -> Option<&str> {
        self.roles.research_pool.as_deref().or_else(|| {
            let mut names = self.pools.keys();
            names
                .next()
                .filter(|_| names.next().is_none())
                .map(String::as_str)
        })
    }

    pub fn planner(&self) -> Option<&str> {
        self.roles
            .planner
            .as_deref()
            .or_else(|| self.worker.as_deref().filter(|name| profile_name(name)))
    }

    pub fn defaults(&self) -> Selection {
        let mut roles = self.roles.clone();
        roles.planner = self.planner().map(str::to_owned);
        roles.research_pool = self.research_pool().map(str::to_owned);
        let mut pools = self.pools.clone();
        pools.retain(|name, _| roles.research_pool.as_ref() == Some(name));
        let mut selected = Selection {
            roles,
            agents: self.profiles(),
            pools,
        };
        selected.prune();
        selected
    }

    pub fn installation(&self, profile: &Profile) -> Result<&Installation, &'static str> {
        self.providers
            .get(&profile.provider)
            .ok_or("provider is not configured in private environment.toml")
    }

    pub fn bind(&self, profile: &Profile) -> Result<Operator, &'static str> {
        profile.bind(self.installation(profile)?)
    }

    fn worker(&self, file: &Path) -> Result<Option<Operator>, Error> {
        let Some(name) = &self.worker else {
            return Ok(None);
        };

        if !profile_name(name) {
            return Ok(None);
        }

        let profile = self
            .profile(name)
            .ok_or_else(|| invalid(file, "worker", "choose a named profile from [agents]"))?;
        self.bind(profile)
            .map(Some)
            .map_err(|e| invalid(file, "worker", e))
    }

    pub fn runtime(&self, file: &Path) -> Result<Option<Runtime>, Error> {
        match self.worker.as_deref() {
            None => Ok(None),
            Some("scripted-ordered") => Ok(Some(Runtime::ScriptedOrdered {})),
            Some("scripted-sorted") => Ok(Some(Runtime::ScriptedSorted {})),
            Some(_) => self
                .worker(file)?
                .map(|op| op.runtime().map_err(|e| invalid(file, "worker", e)))
                .transpose(),
        }
    }
}

// Only explicit preflight or provider grants capture the caller's CLI
// location and login directory. Neither belongs in a plan or journal.
pub(crate) fn launch(selected: &Selected, grant: Provider) -> Result<Box<Launch>, Error> {
    selected_launch(selected, grant, false)
}

pub(super) fn selected_launch(
    selected: &Selected,
    grant: Provider,
    paired_submission: bool,
) -> Result<Box<Launch>, Error> {
    let file = selected.path().ok_or(Error::EnvironmentRequired)?;
    let (env, _) = Environment::read(file)?;
    let runtime = env.runtime(file)?;

    let mismatch = || {
        if paired_submission {
            return Error::ResearchMismatch(grant.info().name, grant.info().label);
        }

        invalid(
            file,
            "worker",
            format!(
                "--allow-provider {} requires a matching {} environment",
                grant.info().name,
                grant.info().label
            ),
        )
    };

    if runtime
        .as_ref()
        .and_then(Runtime::live)
        .is_none_or(|live| live.provider != grant)
    {
        return Err(mismatch());
    }

    let config = env.worker(file)?.ok_or_else(mismatch)?;
    Ok(Box::new(Launch::new(
        grant,
        config,
        env.max_elapsed_seconds,
    )?))
}
