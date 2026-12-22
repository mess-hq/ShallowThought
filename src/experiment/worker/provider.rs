//! Built-in registrations. The portable runtime contains only effective
//! settings. The launch is a transient request from the authorizing client.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use std::{ffi::OsStr, io};

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod echo;

use super::{Error, MAX_ATTEMPTS, Observation, Proposal, claude, codex, live::ProtocolError};
use crate::experiment::{
    plan::Plan,
    process::{self, BUDGET, Local, Running, Status},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Provider {
    Codex,
    Claude,
    #[cfg(test)]
    Echo,
}

pub(in crate::experiment) struct Info {
    pub name: &'static str,
    pub label: &'static str,
    pub grant: &'static str,
    pub login: &'static str,
    pub controls: &'static str,
}

impl Provider {
    pub(in crate::experiment) fn info(self) -> &'static Info {
        match self {
            Self::Codex => &codex::INFO,
            Self::Claude => &claude::INFO,
            #[cfg(test)]
            Self::Echo => &echo::INFO,
        }
    }
}

// The tag and order of fields participate in the assignment ID. The v3
// fixtures and v4 Codex use their original keys. New live runtimes share
// the v5 "provider" field. Empty struct variants reject unexpected keys.
#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(tag = "runtime", rename_all = "kebab-case", deny_unknown_fields)]
pub(in crate::experiment) enum Runtime {
    ScriptedOrdered {},
    ScriptedSorted {},
    Codex {
        codex: codex::Settings,
    },
    Claude {
        provider: claude::Settings,
    },
    #[cfg(test)]
    Echo {
        provider: echo::Settings,
    },
}

pub(in crate::experiment) struct Live<'a> {
    pub provider: Provider,
    pub cli_version: &'a str,
    pub model: &'a str,
}

impl Runtime {
    pub fn live(&self) -> Option<Live<'_>> {
        Some(match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => return None,
            Self::Codex { codex: s } => Live {
                provider: Provider::Codex,
                cli_version: &s.cli_version,
                model: &s.model,
            },
            Self::Claude { provider: s } => Live {
                provider: Provider::Claude,
                cli_version: &s.cli_version,
                model: &s.model,
            },
            #[cfg(test)]
            Self::Echo { provider: s } => Live {
                provider: Provider::Echo,
                cli_version: "1.0.0",
                model: &s.model,
            },
        })
    }

    pub fn valid(&self) -> bool {
        match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => true,
            Self::Codex { codex } => codex.valid(),
            Self::Claude { provider } => provider.valid(),
            #[cfg(test)]
            Self::Echo { provider } => provider.valid(),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::ScriptedOrdered {} => "scripted-ordered",
            Self::ScriptedSorted {} => "scripted-sorted",
            Self::Codex { .. } => Provider::Codex.info().name,
            Self::Claude { .. } => Provider::Claude.info().name,
            #[cfg(test)]
            Self::Echo { .. } => Provider::Echo.info().name,
        }
    }

    pub fn attempts(&self) -> usize {
        if self.live().is_some() {
            1
        } else {
            MAX_ATTEMPTS
        }
    }

    pub fn evidence_version(&self) -> u32 {
        match self {
            Self::ScriptedOrdered {} | Self::ScriptedSorted {} => 3,
            Self::Codex { .. } => 4,
            _ => 5,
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
    pub fn runtime(&self) -> Result<Runtime, &'static str> {
        match self {
            Self::Codex(c) if c.valid() => Ok(Runtime::Codex {
                codex: c.settings(),
            }),
            Self::Claude(c) if c.valid() => Ok(Runtime::Claude {
                provider: c.settings(),
            }),
            Self::Codex(_) => Err(codex::REQUIREMENTS),
            Self::Claude(_) => Err(claude::REQUIREMENTS),
            #[cfg(test)]
            Self::Echo(c) if c.valid() => Ok(Runtime::Echo {
                provider: c.clone(),
            }),
            #[cfg(test)]
            Self::Echo(_) => Err("expected fixture model"),
        }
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

// Both commands are transient and built together. Only the owner may
// launch the generation command, after the check has settled successfully.
pub(super) struct Invocation {
    pub generate: Command,
    pub preflight: Option<Preflight>,
}

pub(super) struct Preflight {
    pub command: Command,
    pub confirmed: fn(&[u8]) -> bool,
    pub confirmation: &'static str,
    pub refusal: &'static str,
}

impl Preflight {
    pub fn start(&mut self, local: &Local<'_>) -> Result<Running, Status> {
        let scratch = crate::experiment::private_dir(local.home())?;
        local.launch_private(&mut self.command, scratch, std::process::Stdio::null())
    }

    // Never return the native streams, even on a failure or an interrupted
    // write. An error collecting the group must leave the intent outstanding.
    pub fn rejection(&self, local: &mut Local<'_>, running: Running) -> io::Result<Option<Status>> {
        let capture = local.finish(running)?;
        let confirmed = capture.status == Status::Exit(0)
            && capture.stderr.iter().all(u8::is_ascii_whitespace)
            // Never pass a context file left by the status process to
            // the generation process in the same private directory.
            && std::fs::read_dir(local.home()).is_ok_and(|mut entries| entries.next().is_none())
            && (self.confirmed)(&capture.stdout);
        Ok((!confirmed).then_some(capture.status))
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
        let login = match &operator {
            Operator::Codex(_) => codex::login()?,
            Operator::Claude(_) => claude::login()?,
            #[cfg(test)]
            Operator::Echo(_) => echo::login(),
        };
        Ok(Self {
            grant,
            operator,
            ceiling: ceiling.unwrap_or(BUDGET.as_secs()),
            login,
        })
    }

    pub(in crate::experiment) fn login_home(&self) -> &Path {
        &self.login.home
    }

    pub(in crate::experiment) fn matches(&self, runtime: &Runtime, ceiling: u64) -> bool {
        runtime
            .live()
            .is_some_and(|live| live.provider == self.grant)
            && self.login.valid()
            && self.ceiling == ceiling
            && self.operator.runtime().as_ref() == Ok(runtime)
    }

    pub(super) fn research(&self, dir: &Path, path: &OsStr, schema: &str) -> io::Result<Command> {
        let Operator::Codex(config) = &self.operator else {
            return Err(io::Error::other("expected Codex research worker"));
        };
        codex::command(config, &self.login, dir, path, schema)
    }

    pub(super) fn prepare(&self, dir: &Path, path: &OsStr) -> io::Result<Invocation> {
        let generate = match &self.operator {
            Operator::Codex(config) => {
                codex::command(config, &self.login, dir, path, super::live::SCHEMA)?
            }
            Operator::Claude(config) => return claude::prepare(config, &self.login, dir, path),
            #[cfg(test)]
            Operator::Echo(_) => echo::command(dir, path),
        };
        Ok(Invocation {
            generate,
            preflight: None,
        })
    }

    // The operator can test the exact selection without a project, prompt,
    // run or generation grant. Never cache the answer for a later run.
    pub(crate) fn preflight(&self, cancel: &AtomicBool) -> Result<String, Error> {
        let path = process::search_path();
        process::search_dirs(&path)?;
        let deadline = Instant::now() + Duration::from_secs(self.ceiling.min(10));
        let mut local = Local::new(cancel, deadline)?;
        let label = self.grant.info().label;
        let mut check = self
            .prepare(local.home(), &path)?
            .preflight
            .ok_or_else(|| Error::Invalid(format!("{label} has no built-in login check")))?;
        let child = check
            .start(&local)
            .map_err(|_| Error::Invalid(check.refusal.into()))?;

        if check.rejection(&mut local, child)?.is_some() {
            return Err(Error::Invalid(check.refusal.into()));
        }

        Ok(check.confirmation.into())
    }

    pub(super) fn decode(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        match &self.operator {
            Operator::Codex(_) => codex::decode(stdout, stderr, success, obs),
            Operator::Claude(config) => claude::decode(config, stdout, stderr, success, obs),
            #[cfg(test)]
            Operator::Echo(_) => echo::decode(stdout),
        }
    }
}

// Check both the named grant and the entire effective selection. A previously
// authorized request cannot spend a different assignment's worker attempt.
pub(in crate::experiment) fn authorize(
    plan: Option<&Plan>,
    launch: Option<&Launch>,
) -> Result<(), Error> {
    let selected = plan.and_then(|p| {
        let runtime = p
            .effective
            .assignment
            .as_ref()
            .map(|a| &a.runtime)
            .or_else(|| p.effective.research().map(|r| &r.runtime))?;
        Some((
            runtime,
            runtime.live()?.provider,
            p.effective.max_elapsed_seconds,
        ))
    });
    match (selected, launch) {
        (None, None) => Ok(()),
        (Some((runtime, _, ceiling)), Some(request)) if request.matches(runtime, ceiling) => Ok(()),
        (Some(_), None) if plan.is_some_and(|p| p.effective.research().is_some()) => {
            Err(Error::ResearchApproval)
        }
        (Some((_, provider, _)), None) => Err(Error::Invalid(format!(
            "{} generation requires explicit {} and an {}",
            provider.info().label,
            provider.info().grant,
            provider.info().login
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
