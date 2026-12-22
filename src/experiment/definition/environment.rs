//! Operator settings. Choose exactly one source, then parse it strictly.
//!
//! The caller resolves a [`Selected`] source once and passes it on. Nothing
//! that receives one may look for a default, so a running service cannot
//! substitute its own settings for those the caller reviewed.

use super::*;
use crate::experiment::process::BUDGET;
use crate::experiment::service;
use crate::experiment::worker::Operator;

const FILE: &str = "environment.toml";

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

#[derive(Deserialize)]
pub(super) struct Environment {
    version: u32,
    pub max_elapsed_seconds: Option<u64>,
    worker: Option<String>,
    #[serde(flatten, deserialize_with = "provider_table")]
    provider: Option<Operator>,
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

        Ok((env, hash))
    }

    pub fn runtime(&self, file: &Path) -> Result<Option<Runtime>, Error> {
        let mismatch = || {
            invalid(
                file,
                "worker",
                "select one worker and its matching settings table",
            )
        };

        match (self.worker.as_deref(), &self.provider) {
            (None, None) => Ok(None),
            (Some("scripted-ordered"), None) => Ok(Some(Runtime::ScriptedOrdered {})),
            (Some("scripted-sorted"), None) => Ok(Some(Runtime::ScriptedSorted {})),
            (Some(name), Some(config)) => {
                let runtime = config
                    .runtime()
                    .map_err(|reason| invalid(file, "worker", reason))?;

                if runtime.name() != name {
                    return Err(mismatch());
                }

                Ok(Some(runtime))
            }
            _ => Err(mismatch()),
        }
    }
}

/// Resolve only the session's private default. A client captures its own
/// login and search path, even when a different terminal started the owner.
pub(in crate::experiment) fn planning_launch(home: &Path) -> Result<Box<Launch>, Error> {
    let dir =
        service::home_at(home, service::HomeAccess::Settings)?.ok_or(Error::EnvironmentRequired)?;
    launch(&Selected::Home(dir.join(FILE)), Provider::Codex)
}

/// Re-read that same file in the owner without substituting its login or PATH.
pub(in crate::experiment) fn planning_settings(
    home: &Path,
) -> Result<(Runtime, u64, String), Error> {
    let file = home.join(FILE);
    let (env, hash) = Environment::read(&file)?;
    let runtime = env.runtime(&file)?.ok_or(Error::EnvironmentRequired)?;

    if !matches!(runtime, Runtime::Codex { .. }) {
        return Err(Error::EnvironmentRequired);
    }

    Ok((
        runtime,
        env.max_elapsed_seconds.unwrap_or(BUDGET.as_secs()),
        hash,
    ))
}

// Flattening Option<Operator> directly would treat a malformed provider
// table as absent, which could silently admit a scripted worker instead.
fn provider_table<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Operator>, D::Error> {
    use serde::de::Error as _;
    let fields = toml::Table::deserialize(de)?;
    let Some(key) = fields.keys().next() else {
        return Ok(None);
    };

    if fields.len() != 1 {
        return Err(D::Error::custom("expected at most one provider table"));
    }

    let label = if valid_name(key) {
        key.as_str()
    } else {
        "provider"
    }
    .to_owned();
    toml::Value::Table(fields)
        .try_into()
        .map(Some)
        .map_err(|_| D::Error::custom(format!("unknown field or invalid settings for {label}")))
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

    let config = env.provider.ok_or_else(mismatch)?;
    Ok(Box::new(Launch::new(
        grant,
        config,
        env.max_elapsed_seconds,
    )?))
}
