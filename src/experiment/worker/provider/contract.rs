//! What a CLI adapter supplies, and the only way to turn it into processes.
//! The policy belongs to the recorded runtime. A preview, a launch and a
//! saved attempt all read it there, so they agree on when a prompt can leave.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{Login, Runtime};
use crate::experiment::{
    Error, private_dir,
    process::{Local, Running, Status},
    worker::{
        Observation, Proposal,
        live::{self, ProtocolError},
    },
};

/// When a prompt can first leave.
#[derive(Clone, Copy, Debug)]
pub(in crate::experiment) enum Policy {
    /// Starting the model process already hands over the prompt.
    Direct,
    /// Another process must confirm the login first, without the prompt.
    Checked(&'static Check),
}

impl Policy {
    pub fn check(self) -> Option<&'static Check> {
        match self {
            Self::Direct => None,
            Self::Checked(check) => Some(check),
        }
    }

    /// What a person reads about the check before consenting.
    pub fn disclosure(self) -> Option<&'static str> {
        self.check().map(|check| check.disclosure)
    }
}

/// One mandatory login check. Every part is required, so an adapter cannot
/// announce a check without the command that performs it.
#[derive(Debug)]
pub(in crate::experiment) struct Check {
    pub disclosure: &'static str,
    /// Completes the login requirement in a generation preview.
    pub condition: &'static str,
    /// Arguments for the adapter's own program. They never hold a prompt.
    pub arguments: &'static [&'static str],
    /// Judges private stdout. Nothing else about it leaves the adapter.
    pub confirmed: fn(&[u8]) -> bool,
    pub confirmation: &'static str,
    pub refusal: &'static str,
}

/// The native half of one bound CLI. It describes processes and reads their
/// output. It never starts one, records one or decides whether to retry.
pub(in crate::experiment::worker) trait Adapter {
    /// The portable settings, whose policy decides how this CLI launches.
    fn runtime(&self) -> Result<Runtime, &'static str>;

    /// Read the login context of the calling client.
    fn login(&self) -> Result<Login, Error>;

    /// Directories that must never become project material.
    fn private_dirs(&self, login: &Login) -> Vec<PathBuf>;

    fn program(&self) -> &str;

    /// Variables beside PATH. They are resolved once for a whole launch, so
    /// a login check and its model call cannot use different accounts.
    fn environment(&self, place: &Place<'_>) -> io::Result<Vec<(String, OsString)>>;

    /// Arrange one tool-free turn that reads its prompt from stdin.
    fn turn(&self, command: &mut Command, dir: &Path, task: Task<'_>) -> io::Result<()>;

    fn proposal(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<Proposal, ProtocolError>;

    fn message(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<String, ProtocolError>;
}

/// What one turn returns. Each keeps its own schema and result type.
#[derive(Clone, Copy, Debug)]
pub(in crate::experiment::worker) enum Task<'a> {
    /// One Go file for a frozen assignment.
    Candidate,
    /// One structured reply in the schema of a read-only role.
    Reply(&'a str),
}

impl<'a> Task<'a> {
    pub fn schema(self) -> &'a str {
        match self {
            Self::Candidate => live::SCHEMA,
            Self::Reply(schema) => schema,
        }
    }
}

/// The private directory, login and search path of one launch.
pub(in crate::experiment::worker) struct Place<'a> {
    pub login: &'a Login,
    pub dir: &'a Path,
    pub path: &'a OsStr,
}

impl Place<'_> {
    fn command(&self, program: &str, variables: &[(String, OsString)]) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.dir)
            .env_clear()
            .env("PATH", self.path)
            .envs(variables.iter().map(|(key, value)| (key, value)));
        command
    }
}

/// Transient commands for one attempt. Only the owner may start them.
pub(in crate::experiment::worker) enum Invocation {
    Direct(Command),
    Checked(Box<Checked>),
}

impl Invocation {
    /// The recorded policy alone picks the shape. A part that cannot be
    /// prepared fails the launch and never falls back to a direct one.
    pub fn prepare(adapter: &dyn Adapter, place: &Place<'_>, task: Task<'_>) -> io::Result<Self> {
        let policy = policy(adapter)?;
        let variables = adapter.environment(place)?;
        let mut generate = place.command(adapter.program(), &variables);
        adapter.turn(&mut generate, place.dir, task)?;

        Ok(match policy {
            Policy::Direct => Self::Direct(generate),
            Policy::Checked(check) => Self::Checked(Box::new(Checked {
                preflight: Preflight::new(check, place.command(adapter.program(), &variables)),
                generate,
            })),
        })
    }
}

/// A model command withheld until its own login check has succeeded.
pub(in crate::experiment::worker) struct Checked {
    preflight: Preflight,
    generate: Command,
}

impl Checked {
    pub fn start(&mut self, local: &Local<'_>) -> Result<Running, Status> {
        self.preflight.start(local)
    }

    /// Release the model command, or the status of a refused check. An
    /// error collecting the check must leave the intent outstanding.
    pub fn settle(
        self,
        local: &mut Local<'_>,
        running: Running,
    ) -> io::Result<Result<Command, Status>> {
        let rejection = self.preflight.rejection(local, running)?;
        Ok(rejection.map_or(Ok(self.generate), Err))
    }

    pub fn refusal(&self) -> &'static str {
        self.preflight.check.refusal
    }
}

/// One login check, with or without a model call to follow.
pub(in crate::experiment::worker) struct Preflight {
    pub check: &'static Check,
    command: Command,
}

impl Preflight {
    /// Prepare the check alone. A direct policy has none.
    pub fn prepare(adapter: &dyn Adapter, place: &Place<'_>) -> io::Result<Option<Self>> {
        let Some(check) = policy(adapter)?.check() else {
            return Ok(None);
        };

        let variables = adapter.environment(place)?;
        let command = place.command(adapter.program(), &variables);
        Ok(Some(Self::new(check, command)))
    }

    fn new(check: &'static Check, mut command: Command) -> Self {
        command.args(check.arguments);
        Self { check, command }
    }

    pub fn start(&mut self, local: &Local<'_>) -> Result<Running, Status> {
        let scratch = private_dir(local.home())?;
        local.launch_private(&mut self.command, scratch, Stdio::null())
    }

    // Never return the native streams, even on a failure or an interrupted
    // write. An error collecting the group must leave the intent outstanding.
    pub fn rejection(&self, local: &mut Local<'_>, running: Running) -> io::Result<Option<Status>> {
        let capture = local.finish(running)?;
        let confirmed = capture.status == Status::Exit(0)
            && capture.stderr.iter().all(u8::is_ascii_whitespace)
            // Never pass a context file left by the status process to
            // the generation process in the same private directory.
            && self.command.get_current_dir().is_some_and(|dir| {
                std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
            })
            && (self.check.confirmed)(&capture.stdout);
        Ok((!confirmed).then_some(capture.status))
    }
}

fn policy(adapter: &dyn Adapter) -> io::Result<Policy> {
    adapter
        .runtime()
        .map_err(io::Error::other)?
        .policy()
        .ok_or_else(|| io::Error::other("this runtime cannot start"))
}

#[cfg(test)]
mod tests;
