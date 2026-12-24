//! What a CLI adapter supplies, and the only way to turn it into processes.
//! The policy belongs to the recorded runtime. A preview, a launch and a
//! saved attempt all read it there, so they agree on when a prompt can leave.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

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

    /// Variables beside PATH that every phase shares, such as the account
    /// and fixed controls. They are resolved once for a whole launch, so a
    /// login check and its model call cannot use different accounts.
    fn environment(&self, login: &Login) -> io::Result<Vec<(String, OsString)>>;

    /// Names of the variables that hold the directory a phase runs in, such
    /// as TMPDIR. Each phase gets its own value.
    fn workspace(&self) -> &'static [&'static str];

    /// Arrange one tool-free turn that reads its prompt from stdin. Files
    /// for it belong in `dir`, which no login check ever sees.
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

/// The login, search path and private parent directory of one launch.
pub(in crate::experiment::worker) struct Place<'a> {
    pub login: &'a Login,
    pub path: &'a OsStr,
    /// Holds the check's own workspace.
    pub parent: &'a Path,
}

/// The program, account and controls of one launch. Both phases build their
/// command here, so only the directory can differ.
struct Binding<'a> {
    program: &'a str,
    path: &'a OsStr,
    variables: Vec<(String, OsString)>,
    workspace: &'static [&'static str],
}

impl<'a> Binding<'a> {
    fn resolve(adapter: &'a dyn Adapter, place: &Place<'a>) -> io::Result<Self> {
        Ok(Self {
            program: adapter.program(),
            path: place.path,
            variables: adapter.environment(place.login)?,
            workspace: adapter.workspace(),
        })
    }

    fn command(&self, dir: &Path) -> Command {
        let mut command = Command::new(self.program);
        command
            .current_dir(dir)
            .env_clear()
            .env("PATH", self.path)
            .envs(self.variables.iter().map(|(key, value)| (key, value)))
            .envs(self.workspace.iter().map(|key| (key, dir)));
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
    pub fn prepare(
        adapter: &dyn Adapter,
        place: &Place<'_>,
        dir: &Path,
        task: Task<'_>,
    ) -> io::Result<Self> {
        // A CLI can look for context in every directory above its own, so a
        // check inside the model's directory could still see staged files.
        if place.parent.starts_with(dir) {
            return Err(io::Error::other("login check inside the model workspace"));
        }

        let policy = policy(adapter)?;
        let binding = Binding::resolve(adapter, place)?;
        let mut generate = binding.command(dir);
        adapter.turn(&mut generate, dir, task)?;

        Ok(match policy {
            Policy::Direct => Self::Direct(generate),
            Policy::Checked(check) => Self::Checked(Box::new(Checked {
                preflight: Preflight::new(check, &binding, place.parent)?,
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
    pub fn start(self, local: &Local<'_>) -> Result<Withheld, Status> {
        Ok(Withheld {
            checking: self.preflight.start(local)?,
            generate: self.generate,
        })
    }

    pub fn refusal(&self) -> &'static str {
        self.preflight.check.refusal
    }
}

/// A started check beside the model command that depends on it.
pub(in crate::experiment::worker) struct Withheld {
    checking: Checking,
    generate: Command,
}

impl Withheld {
    /// Release the model command, or the status of a refused check. An
    /// error collecting the check must leave the intent outstanding.
    pub fn settle(self, local: &mut Local<'_>) -> io::Result<Result<Command, Status>> {
        let rejection = self.checking.rejection(local)?;
        Ok(rejection.map_or(Ok(self.generate), Err))
    }
}

/// One login check, with or without a model call to follow. It runs in an
/// empty workspace of its own, so files staged for a turn cannot fail it.
pub(in crate::experiment::worker) struct Preflight {
    pub check: &'static Check,
    command: Command,
    workspace: TempDir,
}

impl Preflight {
    /// Prepare the check alone. A direct policy has none.
    pub fn prepare(adapter: &dyn Adapter, place: &Place<'_>) -> io::Result<Option<Self>> {
        let Some(check) = policy(adapter)?.check() else {
            return Ok(None);
        };

        let binding = Binding::resolve(adapter, place)?;
        Self::new(check, &binding, place.parent).map(Some)
    }

    fn new(check: &'static Check, binding: &Binding<'_>, parent: &Path) -> io::Result<Self> {
        let workspace = private_dir(parent)?;
        let mut command = binding.command(workspace.path());
        command.args(check.arguments);
        Ok(Self {
            check,
            command,
            workspace,
        })
    }

    pub fn start(mut self, local: &Local<'_>) -> Result<Checking, Status> {
        let running = local.launch_private(&mut self.command, self.workspace, Stdio::null())?;
        Ok(Checking {
            check: self.check,
            running,
        })
    }
}

/// A check in progress. Its workspace travels with the process.
pub(in crate::experiment::worker) struct Checking {
    check: &'static Check,
    running: Running,
}

impl Checking {
    // Never return the native streams, even on a failure or an interrupted
    // write. An error collecting the group must leave the intent outstanding.
    pub fn rejection(self, local: &mut Local<'_>) -> io::Result<Option<Status>> {
        // Dropping the workspace deletes it, so hold it through inspection.
        let (capture, workspace) = local.collect(self.running)?;
        let confirmed = capture.status == Status::Exit(0)
            && capture.stderr.iter().all(u8::is_ascii_whitespace)
            // A status command has nothing to write. Refuse any entry, even
            // one named like a file that a turn would stage.
            && std::fs::read_dir(workspace.path())
                .is_ok_and(|mut entries| entries.next().is_none())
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
