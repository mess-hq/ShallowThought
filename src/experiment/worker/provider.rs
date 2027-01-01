//! Built-in registrations. The portable runtime contains only effective
//! settings. The launch is a transient request from the authorizing client.

mod contract;
#[cfg(test)]
mod echo;
mod options;
mod profile;
mod runtime;

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use std::{ffi::OsStr, io};

use serde::{Deserialize, Serialize};

use super::{Error, Observation, Proposal, claude, codex, live::ProtocolError};
use crate::experiment::{
    plan::Plan,
    process::{self, BUDGET, Local},
};

pub(super) use contract::{Adapter, Invocation, Task, Withheld};
pub(in crate::experiment) use contract::{Check, Policy};
use contract::{Place, Preflight};
pub(in crate::experiment) use options::{Options, Setting};
pub(in crate::experiment) use profile::{Installation, Profile};
pub(in crate::experiment) use runtime::{Research, Runtime};

/// What one registered CLI declares before anything is bound to it.
pub(in crate::experiment) struct Info {
    pub name: &'static str,
    pub label: &'static str,
    pub grant: &'static str,
    /// The account alone. `Live::login` adds any check its policy requires.
    pub login: &'static str,
    pub controls: &'static str,
    /// What a person can enter during setup, and where to find it.
    pub version_help: &'static str,
    #[allow(
        dead_code,
        reason = "The desktop Settings client displays this provider-specific guidance"
    )]
    pub model_help: &'static str,
    /// The sandbox setting that an installation must carry, if any.
    pub(super) sandbox: Option<&'static str>,
    /// The optional settings its models can take, in setup order.
    pub options: &'static [Setting],
    pub(super) installation: fn(&Installation) -> bool,
    /// Whether this is an exact model ID that the CLI could take.
    pub(super) model: fn(&str) -> bool,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Provider {
    Codex,
    Claude,
    #[cfg(test)]
    Echo,
}

impl Provider {
    fn describe(self, model: &str, options: &Options) -> String {
        let info = self.info();
        let chosen = info.options.iter().filter_map(|s| s.describe(options));
        [info.label.to_owned(), model.to_owned()]
            .into_iter()
            .chain(chosen)
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub(in crate::experiment) fn info(self) -> &'static Info {
        match self {
            Self::Codex => &codex::INFO,
            Self::Claude => &claude::INFO,
            #[cfg(test)]
            Self::Echo => &echo::INFO,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::experiment) enum Operator {
    Codex(codex::Operator),
    Claude(claude::Operator),
    #[cfg(test)]
    Echo(echo::Settings),
}

impl Operator {
    /// The one place that picks native behavior for a bound CLI.
    fn adapter(&self) -> &dyn Adapter {
        match self {
            Self::Codex(config) => config,
            Self::Claude(config) => config,
            #[cfg(test)]
            Self::Echo(config) => config,
        }
    }

    pub fn runtime(&self) -> Result<Runtime, &'static str> {
        self.adapter().runtime()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    pub home: PathBuf,
    pub config: Option<PathBuf>,
}

impl Login {
    pub fn valid(&self) -> bool {
        self.home.is_absolute() && self.config.as_ref().is_none_or(|dir| dir.is_absolute())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Launch {
    grant: Provider,
    operator: Operator,
    ceiling: u64,
    login: Login,
}

impl Launch {
    pub(in crate::experiment) fn new(
        grant: Provider,
        operator: Operator,
        ceiling: Option<u64>,
    ) -> Result<Self, Error> {
        let login = operator.adapter().login()?;
        Ok(Self {
            grant,
            operator,
            ceiling: ceiling.unwrap_or(BUDGET.as_secs()),
            login,
        })
    }

    /// Keep the client's login, grant and ceiling when targeting the
    /// absolute executable resolved from the approved installation.
    pub(in crate::experiment) fn at(&self, operator: Operator) -> Self {
        Self {
            operator,
            ..self.clone()
        }
    }

    /// Recheck directory identity, not directory timestamps or login
    /// contents. A warm owner's own HOME is never an account selection.
    pub(in crate::experiment) fn account(&self) -> Result<String, Error> {
        let mut directories = self.private_dirs();
        directories.push(self.login.home.clone());
        let mut ids = Vec::new();

        for directory in directories {
            match directory.metadata() {
                Ok(meta) if meta.is_dir() => ids.push(Some((meta.dev(), meta.ino()))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => ids.push(None),
                _ => return Err(Error::Invalid("cannot confirm login directory".into())),
            }
        }

        let variables = self.operator.adapter().environment(&self.login)?;
        Ok(crate::experiment::bundle::digest(&serde_json::to_vec(&(
            ids, variables,
        ))?))
    }

    pub(in crate::experiment) fn private_dirs(&self) -> Vec<PathBuf> {
        self.operator.adapter().private_dirs(&self.login)
    }

    pub(in crate::experiment) fn matches(&self, runtime: &Runtime, ceiling: u64) -> bool {
        runtime
            .live()
            .is_some_and(|live| live.provider == self.grant)
            && self.login.valid()
            && self.ceiling == ceiling
            && self.operator.runtime().as_ref() == Ok(runtime)
    }

    /// The turn runs in `dir`. Any login check gets a workspace of its own
    /// under `parent`. A `parent` that is `dir` or lies below it is refused.
    pub(super) fn prepare(
        &self,
        parent: &Path,
        dir: &Path,
        path: &OsStr,
        task: Task<'_>,
    ) -> io::Result<Invocation> {
        Invocation::prepare(
            self.operator.adapter(),
            &self.place(parent, path),
            dir,
            task,
        )
    }

    // The operator can test the exact selection without a project, prompt,
    // run or generation grant. Never cache the answer for a later run.
    pub(crate) fn preflight(&self, cancel: &AtomicBool) -> Result<String, Error> {
        let path = process::search_path();
        process::search_dirs(&path)?;
        let deadline = Instant::now() + Duration::from_secs(self.ceiling.min(10));
        let mut local = Local::new(cancel, deadline)?;
        let label = self.grant.info().label;
        let place = self.place(local.home(), &path);
        let preflight = Preflight::prepare(self.operator.adapter(), &place)?
            .ok_or_else(|| Error::Invalid(format!("{label} has no built-in login check")))?;
        let check = preflight.check;
        let refused = || Error::Invalid(check.refusal.into());
        let checking = preflight.start(&local).map_err(|_| refused())?;

        if checking.rejection(&mut local)?.is_some() {
            return Err(refused());
        }

        Ok(check.confirmation.into())
    }

    pub(super) fn proposal(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        self.operator
            .adapter()
            .proposal(stdout, stderr, success, obs)
    }

    pub(super) fn message(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<String, ProtocolError> {
        self.operator
            .adapter()
            .message(stdout, stderr, success, obs)
    }

    fn place<'a>(&'a self, parent: &'a Path, path: &'a OsStr) -> Place<'a> {
        Place {
            login: &self.login,
            path,
            parent,
        }
    }
}

// Check both the named grant and the entire effective selection. A previously
// authorized request cannot spend a different assignment's worker attempt.
pub(in crate::experiment) fn authorize(
    plan: Option<&Plan>,
    launch: Option<&Launch>,
) -> Result<(), Error> {
    let research = plan.and_then(|p| p.effective.research());
    let selected = plan.and_then(|p| {
        let runtime = p
            .effective
            .assignment
            .as_ref()
            .map(|a| &a.runtime)
            .or_else(|| research.map(|r| &r.runtime))?;
        Some((runtime, runtime.live()?, p.effective.max_elapsed_seconds))
    });
    match (selected, launch) {
        (None, None) => Ok(()),
        (Some((runtime, _, ceiling)), Some(request)) if request.matches(runtime, ceiling) => Ok(()),
        (Some((runtime, _, _)), None) if research.is_some() => {
            Err(Error::ResearchGrantRequired(runtime.name()))
        }
        (Some((runtime, live, _)), Some(_)) if research.is_some() => Err(Error::Invalid(format!(
            "research requires the matching {} environment and --allow-provider {}",
            live.provider.info().label,
            runtime.name()
        ))),
        (Some((_, live, _)), None) => Err(Error::Invalid(format!(
            "{} generation requires explicit {} and an {}",
            live.provider.info().label,
            live.provider.info().grant,
            live.login()
        ))),
        (_, Some(request)) => Err(Error::Invalid(format!(
            "{} requires the matching {} assignment and environment",
            request.grant.info().grant,
            request.grant.info().label
        ))),
    }
}

pub(super) fn identifier(s: &str) -> bool {
    s.len() <= 96
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub(super) fn executable(s: &str) -> bool {
    let path = Path::new(s);
    identifier(s) || (path.is_absolute() && path.file_name().is_some() && !s.contains('\0'))
}

pub(super) fn selector_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
