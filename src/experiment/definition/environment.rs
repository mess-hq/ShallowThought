//! Operator settings. Choose exactly one source, then parse it strictly.
//!
//! The caller resolves a [`Selected`] source once and passes it on. Nothing
//! that receives one may look for a default, so a running service cannot
//! substitute its own settings for those the caller reviewed.

use super::agents::{Roles, Selection, profile_name};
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

    pub(super) fn path(&self) -> Option<&Path> {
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
    pub agents: BTreeMap<String, Profile>,
    #[serde(default)]
    pub roles: Roles,
}

impl Environment {
    pub fn read(file: &Path) -> Result<(Self, String), Error> {
        let (env, hash) = definition::<Self>(file)?;
        version(file, env.version)?;

        if env
            .max_elapsed_seconds
            .is_some_and(|s| !(1..=BUDGET.as_secs()).contains(&s))
        {
            return Err(invalid(
                file,
                "max_elapsed_seconds",
                format!("use 1–{} seconds", BUDGET.as_secs()),
            ));
        }

        if !env.roles.valid() || env.worker.as_deref().is_some_and(|n| !valid_name(n)) {
            return Err(invalid(file, "roles", "use lowercase profile names"));
        }

        for (name, profile) in &env.agents {
            if !profile_name(name) || !profile.valid() {
                return Err(invalid(
                    file,
                    "agents",
                    "check profile names, models and supported options",
                ));
            }
        }

        for (&provider, cli) in &env.providers {
            if !cli.valid(provider) {
                return Err(invalid(
                    file,
                    provider.info().name,
                    "check executable, cli_version and enforced CLI settings",
                ));
            }
        }

        Ok((env, hash))
    }

    pub fn defaults(&self) -> Selection {
        let mut roles = self.roles.clone();

        if roles.planner.is_none() {
            roles.planner = self.worker.clone().filter(|n| profile_name(n));
        }

        if roles.planner.is_none() {
            let mut available = self.agents.iter().filter(|(_, p)| self.bind(p).is_ok());

            if let Some((name, _)) = available.next()
                && available.next().is_none()
            {
                roles.planner = Some(name.clone());
            }
        }

        Selection::referenced(roles, &self.agents)
    }

    pub fn bind(&self, profile: &Profile) -> Result<Operator, &'static str> {
        let cli = self
            .providers
            .get(&profile.provider)
            .ok_or("provider is not configured in private environment.toml")?;
        profile.bind(cli)
    }

    fn worker(&self, file: &Path) -> Result<Option<Operator>, Error> {
        let Some(name) = &self.worker else {
            return Ok(None);
        };

        if !profile_name(name) {
            return Ok(None);
        }

        let profile = self
            .agents
            .get(name)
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

// Only explicit preflight or generation requests capture the caller's CLI
// location and login directory. Neither belongs in a plan or journal.
pub(crate) fn launch(selected: &Selected, grant: Provider) -> Result<Box<Launch>, Error> {
    let file = selected.path().ok_or(Error::EnvironmentRequired)?;
    let (env, _) = Environment::read(file)?;
    let runtime = env.runtime(file)?;

    let mismatch = || {
        invalid(
            file,
            "worker",
            format!(
                "{} requires a matching {} environment",
                grant.info().grant,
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
