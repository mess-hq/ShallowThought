//! What the host must provide before a workload may start. A backend refuses
//! when any control is missing. There is no fallback to an unconfined launch.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process_group};

use super::super::{confirm_stopped, group_live};
use super::Control;
use super::admission::Refusal;
use super::policy;
use super::supervise::GRACE;
use crate::experiment::execution::diagnostics::Boundary;
use crate::experiment::execution::{Mode, Phase};

/// The file name every staged program runs under.
pub(super) const PROGRAM: &str = "program";

/// One program about to run in a phase directory.
pub(super) struct Launch<'a> {
    pub phase: Phase,
    /// Holds this phase's files and is the working directory.
    pub dir: &'a Path,
    pub args: &'a [OsString],
    /// The one existing file the program may write.
    pub writable: &'a Path,
    /// The compiled standard library, for a build alone.
    pub library: Option<&'a Path>,
    pub memory_bytes: u64,
}

/// What one process used so far. The CPU time includes the launcher that the
/// program replaced. The memory peak starts over with each image.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Usage {
    pub cpu: Duration,
    pub peak_bytes: u64,
}

/// Points in one launch. An owner that has to outlive this process saves the
/// group at `Started`. The program runs unwatched until the hook returns, so
/// keep it short, and request cancellation if saving fails. Tests hold a
/// barrier here.
#[derive(Clone, Copy, Debug)]
pub(super) enum Event<'a> {
    Started(Pid),
    /// The program's own image replaced the launcher.
    Running(Pid),
    /// Everything captured from stdout so far.
    Output(&'a [u8]),
}

pub(super) trait Backend {
    fn mode(&self) -> Mode;

    /// Fingerprint of the rules, arguments and numbers behind the boundary.
    /// A change in the code that applies them needs a new runner version.
    fn policy(&self) -> String;

    /// Confirm on this host, now, that the phase can be confined.
    fn preflight(
        &self,
        phase: Phase,
        home: &Path,
        control: &Control<'_>,
    ) -> Result<Boundary, Refusal>;

    fn command(&self, launch: &Launch<'_>) -> io::Result<Command>;

    /// Whether the staged program, and not its launcher, is this process.
    /// Must also answer for a child that has exited and is not yet reaped.
    fn reached(&self, pid: Pid) -> io::Result<bool>;

    /// `None` means this backend never measures. An error means that a
    /// measurement the limits depend on was lost.
    fn usage(&self, pid: Pid) -> io::Result<Option<Usage>>;

    /// Confirm that the whole group is gone after its leader was reaped.
    fn confirm(&self, killed: Result<(), Errno>, group: Pid) -> io::Result<()> {
        group_gone(killed, group)
    }

    fn observe(&self, _: Event<'_>) {}
}

/// A host without a complete boundary. It knows the reviewed policy, cannot
/// enforce it and so refuses both phases.
pub(super) struct Missing;

impl Backend for Missing {
    fn mode(&self) -> Mode {
        Mode::Isolated
    }

    fn policy(&self) -> String {
        policy::identity()
    }

    fn preflight(&self, _: Phase, _: &Path, _: &Control<'_>) -> Result<Boundary, Refusal> {
        Err(Refusal::Enforcement(format!(
            "no backend on {}/{} enforces filesystem, network, process, memory and scratch limits",
            std::env::consts::OS,
            std::env::consts::ARCH
        )))
    }

    fn command(&self, _: &Launch<'_>) -> io::Result<Command> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn reached(&self, _: Pid) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn usage(&self, _: Pid) -> io::Result<Option<Usage>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub(super) fn group_gone(killed: Result<(), Errno>, group: Pid) -> io::Result<()> {
    confirm_stopped(
        killed,
        || test_kill_process_group(group),
        || group_live(group),
        GRACE,
    )
}
