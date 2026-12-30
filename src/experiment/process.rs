//! Local execution on Linux and macOS. A process group lets us stop
//! the toolchain and its children together without interpreting saved argv.

mod isolated;
mod measured;

pub(super) use measured::ChildUsage;

pub(super) use isolated::go;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{Access, AtFlags, CWD, OFlags, accessat, fcntl_getfl, fcntl_setfl};
use rustix::io::Errno;
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process_group, test_kill_process_group, waitid,
};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use thiserror::Error;

use super::{
    Inputs,
    evaluate::{Role, Step},
};

pub(super) const LIMIT: usize = 64 * 1024;
pub(super) const BUDGET: Duration = Duration::from_secs(300);
/// How long a stopped process group may take to disappear.
const CLEANUP: Duration = Duration::from_millis(500);
/// How long private output may stay open once its writer has exited.
const CLOSE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Error)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    #[error("exit {0}")]
    Exit(i32),
    #[error("signal {0}")]
    Signal(i32),
    #[error("timeout")]
    Timeout,
    #[error("output limit exceeded")]
    OutputLimit,
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Io(String),
}

impl From<io::Error> for Status {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Capture {
    pub status: Status,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Capture {
    pub fn stopped(status: Status) -> Self {
        Self {
            status,
            stdout: vec![],
            stderr: vec![],
        }
    }
}

/// A child was launched but its wait or group cleanup is unconfirmed.
/// Only the owning operation may retain these bytes as partial evidence.
pub(super) struct Unsettled {
    pub error: io::Error,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub(super) struct Running {
    started: Instant,
    child: Child,
    scratch: TempDir,
    private_streams: bool,
}

fn spawn(command: &mut Command) -> io::Result<Child> {
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
}

pub(super) struct Local<'a> {
    home: TempDir,
    path: OsString,
    deadline: Instant,
    expired: Option<&'a (dyn Fn() -> bool + Sync)>,
    cancel: &'a AtomicBool,
}

impl<'a> Local<'a> {
    pub fn new(cancel: &'a AtomicBool, deadline: Instant) -> io::Result<Self> {
        Self::in_dir(
            cancel,
            deadline,
            &std::path::absolute(std::env::temp_dir())?,
            &search_path(),
        )
    }

    pub fn in_dir(
        cancel: &'a AtomicBool,
        deadline: Instant,
        parent: &std::path::Path,
        path: &OsStr,
    ) -> io::Result<Self> {
        Ok(Self {
            home: super::private_dir(parent)?,
            path: path.to_owned(),
            deadline,
            expired: None,
            cancel,
        })
    }

    /// A caller can impose an earlier cutoff on its own clock. Both the
    /// final spawn gate and every monitor poll consult it.
    pub fn with_expiry(mut self, expired: &'a (dyn Fn() -> bool + Sync)) -> Self {
        self.expired = Some(expired);
        self
    }

    pub fn invoke(&mut self, inputs: &Inputs, step: Step) -> Capture {
        match self.start(inputs, step) {
            Ok(running) => self
                .finish(running)
                .unwrap_or_else(|e| Capture::stopped(Status::Io(e.to_string()))),
            Err(status) => Capture::stopped(status),
        }
    }

    // Hold the dispatch guard through spawn, then release it while waiting.
    // Only the owner with a live Child handle can stop this process group.
    pub fn start(&self, inputs: &Inputs, step: Step) -> Result<Running, Status> {
        if let Some(status) = self.stop() {
            return Err(status);
        }

        self.prepare(inputs, step)
    }

    pub fn finish(&mut self, running: Running) -> io::Result<Capture> {
        self.collect(running).map(|(capture, _)| capture)
    }

    pub fn command(&mut self, command: &mut Command) -> Result<Capture, Status> {
        let scratch = tempfile::tempdir_in(&self.home)?;
        let running = self.launch(command, scratch)?;
        Ok(self.finish(running)?)
    }

    pub fn launch(&self, command: &mut Command, scratch: TempDir) -> Result<Running, Status> {
        self.launch_with_input(command.stdin(Stdio::null()), scratch, false)
    }

    pub fn home(&self) -> &std::path::Path {
        self.home.path()
    }

    // Private prompts, login checks and replies stay out of partial diagnostics.
    // Accept this stream only when the writer has actually closed its pipes.
    pub fn launch_private(
        &self,
        command: &mut Command,
        scratch: TempDir,
        input: impl Into<Stdio>,
    ) -> Result<Running, Status> {
        self.launch_with_input(command.stdin(input), scratch, true)
    }

    fn launch_with_input(
        &self,
        command: &mut Command,
        scratch: TempDir,
        private_streams: bool,
    ) -> Result<Running, Status> {
        if let Some(status) = self.stop() {
            return Err(status);
        }

        Ok(Running {
            started: Instant::now(),
            child: spawn(command)?,
            scratch,
            private_streams,
        })
    }

    // The writer must be settled before its owner inspects any deliverable.
    pub fn collect(&mut self, running: Running) -> io::Result<(Capture, TempDir)> {
        self.collect_observed(running).map_err(|loss| loss.error)
    }

    pub fn collect_observed(&mut self, running: Running) -> Result<(Capture, TempDir), Unsettled> {
        self.observe(running, None)
    }

    fn observe(
        &mut self,
        running: Running,
        meter: Option<&mut measured::Meter>,
    ) -> Result<(Capture, TempDir), Unsettled> {
        let (mut stdout, mut stderr) = (vec![], vec![]);

        let status = match self.supervise_child(
            running.child,
            &mut stdout,
            &mut stderr,
            running.private_streams,
            meter,
        ) {
            Ok(status) => status,
            Err(e) => {
                // Cleanup was not confirmed. Leave the intent outstanding
                // and retain the workspace and non-private observations.
                self.home.disable_cleanup(true);
                let scratch = running.scratch.keep();

                if !running.private_streams {
                    let _ = fs::write(scratch.join("partial.stdout"), &stdout);
                    let _ = fs::write(scratch.join("partial.stderr"), &stderr);
                }

                return Err(Unsettled {
                    error: e,
                    stdout,
                    stderr,
                });
            }
        };
        Ok((
            Capture {
                status,
                stdout,
                stderr,
            },
            running.scratch,
        ))
    }

    pub(super) fn stop(&self) -> Option<Status> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(Status::Cancelled)
        } else if Instant::now() >= self.deadline || self.expired.is_some_and(|expired| expired()) {
            Some(Status::Timeout)
        } else {
            None
        }
    }

    fn prepare(&self, inputs: &Inputs, step: Step) -> Result<Running, Status> {
        // Each invocation sees a fresh copy. Only the disposable tool cache
        // in HOME is shared across invocations of this one experiment.
        let scratch = tempfile::tempdir_in(&self.home)?;
        let dir = scratch.path();
        fs::write(dir.join("evaluate.sh"), &inputs.checks.launcher)?;

        if let Some(role) = step.role() {
            let implementation = match role {
                Role::Candidate => &inputs.candidate,
                Role::Baseline => &inputs.checks.baseline,
            };
            fs::write(dir.join("implementation"), implementation)?;
            fs::write(dir.join("evaluator"), &inputs.checks.evaluator)?;
            fs::write(dir.join("contract.json"), &inputs.checks.contract)?;
        }

        let [program, script, action] = step.command();
        let mut command = Command::new(program);
        command
            .args([script, action])
            .current_dir(dir)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.home.path())
            .env("TMPDIR", dir);
        self.launch(&mut command, scratch)
    }

    #[cfg(test)]
    fn supervise(
        &self,
        child: Child,
        stdout: &mut Vec<u8>,
        stderr: &mut Vec<u8>,
        require_eof: bool,
    ) -> io::Result<Status> {
        self.supervise_child(child, stdout, stderr, require_eof, None)
    }

    fn supervise_child(
        &self,
        mut child: Child,
        stdout: &mut Vec<u8>,
        stderr: &mut Vec<u8>,
        require_eof: bool,
        mut meter: Option<&mut measured::Meter>,
    ) -> io::Result<Status> {
        let pid = Pid::from_child(&child);
        let reason = self.monitor(
            &mut child,
            pid,
            stdout,
            stderr,
            require_eof,
            meter.as_deref_mut(),
        );

        // NOWAIT keeps the leader's PID reserved until we signal its group.
        // A descendant holding a pipe open must not keep the runner waiting.
        let killed = kill_process_group(pid, Signal::KILL);

        if killed.is_err() && !matches!(reason, Ok(None)) {
            let _ = child.kill();
        }

        let exit = match meter {
            Some(timing) => timing.reap(pid)?,
            None => child.wait()?,
        };

        confirm_stopped(
            killed,
            || test_kill_process_group(pid),
            || group_live(pid),
            CLEANUP,
        )?;

        match reason {
            Ok(Some(reason)) => return Ok(reason),
            Err(error) => return Ok(Status::Io(error.to_string())),
            Ok(None) => {}
        }

        Ok(match exit.code() {
            Some(code) => Status::Exit(code),
            None => Status::Signal(exit.signal().unwrap_or_default()),
        })
    }

    fn monitor(
        &self,
        child: &mut Child,
        pid: Pid,
        stdout: &mut Vec<u8>,
        stderr: &mut Vec<u8>,
        require_eof: bool,
        mut meter: Option<&mut measured::Meter>,
    ) -> io::Result<Option<Status>> {
        let wake = measured::Wake::open(pid, meter.is_some())?;
        let mut out = nonblocking(child.stdout.take())?;
        let mut err = nonblocking(child.stderr.take())?;
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let mut exited = None;

        loop {
            // macOS also answers for a child that is only stopped, although we
            // ask for exits. A stopped child still owes an ending.
            let done = waitid(WaitId::Pid(pid), options)?
                .is_some_and(|status| status.exited() || status.killed() || status.dumped());

            if done && let Some(timing) = meter.as_deref_mut() {
                timing.observed();
            }

            let drained = drain(&mut out, stdout)?.max(drain(&mut err, stderr)?);

            if drained == Drained::Overflow {
                return Ok(Some(Status::OutputLimit));
            }

            if let Some(stop) = self.stop() {
                return Ok(Some(stop));
            }

            if done && (!require_eof || drained == Drained::Closed) {
                return Ok(None);
            }

            // A loaded macOS has closed the pipes up to 27 ms after it reported
            // the exit. A descendant can hold them open for good.
            if done && exited.get_or_insert_with(Instant::now).elapsed() >= CLOSE {
                return Err(io::Error::other("incomplete output at process exit"));
            }

            wake.wait(done)?;
        }
    }
}

// A signal only starts the end of a group, so wait for the group itself. Every
// member may still be exiting after a normal exit, timeout or output overflow.
//
// macOS refuses a signal to a group that holds only its unreaped leader. It can
// repeat that for about a millisecond after the leader is reaped, although no
// member is left. A refusal is therefore no answer yet. It gets the same wait,
// and stands if anything is still there at the end. Nothing here signals again,
// because the leader is gone and its ID may pass to another process. Never
// transfer this probe to a new owner.
fn confirm_stopped(
    killed: Result<(), Errno>,
    probe: impl Fn() -> Result<(), Errno>,
    live: impl Fn() -> io::Result<bool>,
    grace: Duration,
) -> io::Result<()> {
    let until = Instant::now() + grace;

    while probe() != Err(Errno::SRCH) {
        // Members left only as zombies have stopped. Their reaper may be
        // an init that reaps slowly, or never, so do not wait for it.
        if matches!(live(), Ok(false)) {
            break;
        }

        if Instant::now() >= until {
            return Err(io::Error::other(match killed {
                Err(error) if error != Errno::SRCH => {
                    format!("cannot stop child process group: {error}")
                }
                _ => "cannot confirm child process group cleanup".into(),
            }));
        }

        thread::sleep(Duration::from_millis(5));
    }

    Ok(())
}

// Whether any member of the process group can still run code. A zombie holds
// only its process ID, so a group of zombies counts as stopped. An error means
// the answer is unknown, and the caller keeps probing as before.
#[cfg(target_os = "linux")]
fn group_live(group: Pid) -> io::Result<bool> {
    let group = group.as_raw_nonzero().to_string();

    for entry in fs::read_dir("/proc")? {
        let entry = entry?;

        if !entry.file_name().as_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }

        let stat = match fs::read(entry.path().join("stat")) {
            Ok(stat) => stat,
            // The process exited between listing and reading.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) if e.raw_os_error() == Some(Errno::SRCH.raw_os_error()) => continue,
            Err(e) => return Err(e),
        };
        // The command name may contain spaces and parentheses. The fields
        // after its closing parenthesis start with state, ppid and pgrp.
        let malformed = || io::Error::other("unexpected /proc stat format");
        let end = stat
            .iter()
            .rposition(|&b| b == b')')
            .ok_or_else(malformed)?;
        let mut fields = stat[end + 1..]
            .split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty());
        let (Some(state), Some(_), Some(pgrp)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(malformed());
        };
        if pgrp == group.as_bytes() && !matches!(state, b"Z" | b"X") {
            return Ok(true);
        }
    }

    Ok(false)
}

// macOS has no procfs here. Keep relying on the group probe alone.
#[cfg(not(target_os = "linux"))]
fn group_live(_: Pid) -> io::Result<bool> {
    Ok(true)
}

fn nonblocking<T: AsFd>(pipe: Option<T>) -> io::Result<T> {
    let pipe = pipe.ok_or_else(|| io::Error::other("missing evaluator pipe"))?;
    fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
    Ok(pipe)
}

/// A pipe after reading what it held, ordered so that the greater of two
/// decides for both.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Drained {
    Closed,
    Open,
    Overflow,
}

fn drain(pipe: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<Drained> {
    let remaining = LIMIT + 1 - bytes.len();

    let state = match pipe.take(remaining as u64).read_to_end(bytes) {
        Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
        Err(_) => Drained::Open,
        Ok(_) => Drained::Closed,
    };

    if bytes.len() > LIMIT {
        bytes.truncate(LIMIT);
        return Ok(Drained::Overflow);
    }

    Ok(state)
}

/// Pair an external time with the local clock used to measure an interval.
pub(super) fn sample_time<T>(
    read: impl FnOnce() -> T,
    instant: impl FnOnce() -> Instant,
) -> (T, Instant) {
    // Anchor the local interval after the external reading. A pause
    // between the two samples must never be charged to both clocks.
    let time = read();
    (time, instant())
}

pub(super) fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

pub(super) fn search_dirs(path: &OsStr) -> io::Result<Vec<PathBuf>> {
    // Each step changes directory. Empty and relative entries would resolve
    // there, and some /bin/sh implementations parse '%' as a PATH directive.
    let dirs: Vec<_> = std::env::split_paths(path).collect();

    if path.as_bytes().contains(&b'%') || dirs.iter().any(|dir| !dir.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PATH must contain only absolute directories without empty entries or '%'",
        ));
    }

    Ok(dirs)
}

fn tools(path: &OsStr) -> io::Result<Vec<PathBuf>> {
    let dirs = search_dirs(path)?;
    let mut files = Vec::new();

    for name in ["go", "mv"] {
        let start = files.len();

        for dir in &dirs {
            let file = dir.join(name);

            match accessat(CWD, &file, Access::EXEC_OK, AtFlags::EACCESS) {
                Err(Errno::NOENT | Errno::NOTDIR | Errno::ACCESS) => continue,
                Err(e) => return Err(e.into()),
                Ok(()) => {}
            }

            // A shell may continue the search if exec fails (for example,
            // a script with a missing interpreter). Cover fallbacks in order.
            if file.metadata()?.is_file() {
                files.push(file);
            }
        }

        if files.len() == start {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no executable {name} on PATH"),
            ));
        }
    }

    Ok(files)
}

pub(super) fn file_digest(target: PathBuf) -> io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut reader = fs::File::open(target)?;
    let mut buf = [0; 65536];
    let mut binary = Sha256::new();

    loop {
        let n = reader.read(&mut buf)?;

        if n == 0 {
            break;
        }

        binary.update(&buf[..n]);
    }

    Ok(binary.finalize().into())
}

// Re-running "go version" would itself be an extra launch. Bind continuation
// to the actual binaries on this trusted host without executing any of them.
pub(super) fn context(path: &OsStr) -> io::Result<String> {
    use sha2::{Digest, Sha256};

    let tools = tools(path)?;
    let mut hash = Sha256::new();
    hash.update(path.as_bytes());
    hash.update([0]);
    let files = [std::env::current_exe()?, PathBuf::from("/bin/sh")];

    for (index, file) in files.into_iter().chain(tools).enumerate() {
        let target = file.canonicalize()?;

        // A copy of tho is fine. Both a tool's invocation path and its
        // symlink target can affect toolchain selection.
        if index != 0 {
            hash.update(file.as_os_str().as_bytes());
            hash.update([0]);
            hash.update(target.as_os_str().as_bytes());
            hash.update([0]);
        }

        hash.update(file_digest(target)?);
    }

    Ok(super::bundle::digest(&hash.finalize()))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{PipeWriter, Write};
    use std::os::fd::OwnedFd;

    use rustix::process::{getpid, kill_process};

    use super::*;

    #[test]
    fn lookup_uses_effective_permissions_and_keeps_shell_fallbacks_in_order() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let dirs = ["shadow", "first", "second"].map(|name| root.path().join(name));
        let path = std::env::join_paths(&dirs).unwrap();

        for dir in &dirs {
            fs::create_dir(dir).unwrap();
            for name in ["go", "mv"] {
                let file = dir.join(name);
                fs::write(&file, name).unwrap();
                let mode = if dir != &dirs[0] {
                    0o700
                } else if rustix::process::geteuid().is_root() {
                    0o644
                } else {
                    0o645
                };
                fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
            }
        }

        assert_eq!(
            tools(&path).unwrap(),
            [
                dirs[1].join("go"),
                dirs[2].join("go"),
                dirs[1].join("mv"),
                dirs[2].join("mv")
            ]
        );
        assert!(tools(dirs[0].as_os_str()).is_err());
    }

    // Re-enter the test executable so these checks need no shell or toolchain.
    fn helper(mode: &str) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "experiment::process::tests::supervisor",
            "--nocapture",
        ])
        .env_clear()
        .env("THO_SUPERVISOR_TEST_CHILD", mode);
        cmd
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_left_only_as_zombies_counts_as_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = spawn(helper("sleeper").current_dir(dir.path())).unwrap();
        let pid = Pid::from_child(&child);
        assert!(group_live(pid).unwrap());
        child.kill().unwrap();
        // Leave the leader unreaped. The group still exists for signals.
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        assert!(waitid(WaitId::Pid(pid), options).unwrap().is_some());
        assert_eq!(test_kill_process_group(pid), Ok(()));
        assert!(!group_live(pid).unwrap());
        child.wait().unwrap();
        assert_eq!(test_kill_process_group(pid), Err(Errno::SRCH));
        assert!(!group_live(pid).unwrap());
    }

    #[test]
    fn a_refused_signal_waits_for_the_group_and_stands_if_it_remains() {
        use std::cell::Cell;

        const PERM: Result<(), Errno> = Err(Errno::PERM);
        const GONE: Result<(), Errno> = Err(Errno::SRCH);
        let grace = Duration::from_millis(60);

        // What each probe answers in turn. The last answer repeats.
        let confirm = |killed, answers: &[Result<(), Errno>]| {
            let next = Cell::new(0);
            confirm_stopped(
                killed,
                || {
                    let index = next.replace(next.get() + 1);
                    answers[index.min(answers.len() - 1)]
                },
                || Ok(true),
                grace,
            )
            .map_err(|e| e.to_string())
        };

        // Observed on macOS. The refusal outlived the reaped leader by 1.1 ms.
        assert_eq!(confirm(PERM, &[PERM, PERM, GONE]), Ok(()));
        assert_eq!(confirm(PERM, &[GONE]), Ok(()));
        assert_eq!(confirm(Ok(()), &[Ok(()), GONE]), Ok(()));

        for remains in [PERM, Ok(())] {
            let refused = confirm(PERM, &[remains]).unwrap_err();
            assert!(refused.starts_with("cannot stop"), "{refused}");
            let silent = confirm(Ok(()), &[remains]).unwrap_err();
            assert!(silent.starts_with("cannot confirm"), "{silent}");
        }
    }

    #[test]
    fn a_real_survivor_of_a_refused_signal_is_still_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = spawn(helper("sleeper").current_dir(dir.path())).unwrap();
        let pid = Pid::from_child(&child);

        let confirm = || {
            confirm_stopped(
                Err(Errno::PERM),
                || test_kill_process_group(pid),
                || group_live(pid),
                Duration::from_millis(100),
            )
        };

        let error = confirm().unwrap_err().to_string();
        assert!(error.starts_with("cannot stop"), "{error}");
        assert!(child.try_wait().unwrap().is_none(), "the probe stopped it");
        child.kill().unwrap();
        child.wait().unwrap();
        confirm().unwrap();
    }

    #[test]
    fn a_child_that_stops_itself_runs_into_its_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let child = spawn(helper("stopped").current_dir(dir.path())).unwrap();

        // Supervise only once the whole child has stopped. NOWAIT leaves the
        // stop for monitor to see, because macOS does not repeat a consumed one.
        let options = WaitIdOptions::STOPPED | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let seen = waitid(WaitId::Pid(Pid::from_child(&child)), options).unwrap();
        assert!(seen.unwrap().stopped(), "the helper ended instead");

        let cancel = AtomicBool::new(false);
        let local = Local::new(&cancel, Instant::now() + Duration::from_millis(200)).unwrap();
        let status = local
            .supervise(child, &mut vec![], &mut vec![], false)
            .unwrap();
        assert_eq!(status, Status::Timeout);
    }

    // A child that has already exited while its stdout is still open. The
    // caller holds the last write end and decides when it closes.
    fn exited_with_open_stdout() -> (Child, PipeWriter) {
        let (reader, writer) = io::pipe().unwrap();
        let mut child = helper("fail")
            .stdout(writer.try_clone().unwrap())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        child.stdout = Some(OwnedFd::from(reader).into());

        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let seen = waitid(WaitId::Pid(Pid::from_child(&child)), options).unwrap();
        assert!(seen.unwrap().exited());
        (child, writer)
    }

    #[test]
    fn output_that_closes_shortly_after_the_exit_is_kept() {
        let (child, mut writer) = exited_with_open_stdout();
        let cancel = AtomicBool::new(false);
        let local = Local::new(&cancel, Instant::now() + Duration::from_secs(10)).unwrap();
        let mut stdout = vec![];

        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            let _ = writer.write_all(b"late");
        });

        let status = local
            .supervise(child, &mut stdout, &mut vec![], true)
            .unwrap();
        assert_eq!(status, Status::Exit(7));
        assert!(stdout.ends_with(b"late"));
    }

    #[test]
    fn either_output_left_open_is_refused_but_only_in_private_streams() {
        let incomplete = Status::Io("incomplete output at process exit".into());

        for (private, expected) in [(true, incomplete), (false, Status::Exit(7))] {
            for swapped in [false, true] {
                let (mut child, writer) = exited_with_open_stdout();

                if swapped {
                    let stdout = child.stdout.take().map(OwnedFd::from);
                    child.stdout = child.stderr.take().map(|pipe| OwnedFd::from(pipe).into());
                    child.stderr = stdout.map(Into::into);
                }

                let cancel = AtomicBool::new(false);
                let local = Local::new(&cancel, Instant::now() + Duration::from_secs(10)).unwrap();
                let status = local
                    .supervise(child, &mut vec![], &mut vec![], private)
                    .unwrap();
                assert_eq!(status, expected, "private {private}, stderr {swapped}");
                drop(writer);
            }
        }
    }

    #[test]
    fn waiting_for_an_open_output_cannot_outlast_the_run() {
        for (budget, cancelled, expected) in [
            (Duration::from_millis(100), false, Status::Timeout),
            (Duration::from_secs(10), true, Status::Cancelled),
        ] {
            let (child, writer) = exited_with_open_stdout();
            let cancel = AtomicBool::new(cancelled);
            let local = Local::new(&cancel, Instant::now() + budget).unwrap();
            let status = local
                .supervise(child, &mut vec![], &mut vec![], true)
                .unwrap();
            assert_eq!(status, expected);
            drop(writer);
        }
    }

    #[test]
    fn supervisor() {
        if let Ok(mode) = std::env::var("THO_SUPERVISOR_TEST_CHILD") {
            match mode.as_str() {
                "parent" => {
                    helper("sleeper").status().unwrap();
                }
                "sleeper" => {
                    let file = File::create_new("held").unwrap();
                    file.lock().unwrap();
                    eprintln!("descendant ready");
                    thread::sleep(Duration::from_secs(10));
                }
                "flood" => {
                    let _ = io::stdout().write_all(&vec![b'x'; LIMIT + 1]);
                }
                "stopped" | "terminated" => {
                    let signal = if mode == "stopped" {
                        Signal::STOP
                    } else {
                        Signal::TERM
                    };

                    kill_process(getpid(), signal).unwrap();
                    // Another thread may take the signal, so this one can run
                    // a little further. It must not end the process first.
                    thread::sleep(Duration::from_secs(10));
                }
                "fail" => std::process::exit(7),
                _ => panic!("unexpected mode"),
            }

            return;
        }

        let cancel = AtomicBool::new(false);
        for (mode, expected) in [
            ("fail", Status::Exit(7)),
            // Cleanup sends signal 9, so this ending can only be the child's.
            ("terminated", Status::Signal(15)),
            ("flood", Status::OutputLimit),
            ("parent", Status::Timeout),
        ] {
            let local = Local::new(&cancel, Instant::now() + Duration::from_secs(2)).unwrap();
            let (mut stdout, mut stderr) = (vec![], vec![]);
            let status = local
                .supervise(
                    spawn(helper(mode).current_dir(local.home.path())).unwrap(),
                    &mut stdout,
                    &mut stderr,
                    false,
                )
                .unwrap();
            assert_eq!(
                status,
                expected,
                "{mode}: {}",
                String::from_utf8_lossy(&stderr)
            );

            if mode == "flood" {
                assert_eq!(stdout.len(), LIMIT);
            }

            if mode == "parent" {
                assert!(String::from_utf8_lossy(&stderr).contains("descendant ready"));
                // The grandchild held the lock. The group must release it
                // promptly even if the leader is reaped first.
                let file = File::open(local.home.path().join("held")).unwrap();
                let until = Instant::now() + Duration::from_secs(1);
                while file.try_lock().is_err() {
                    assert!(Instant::now() < until, "descendant survived timeout");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}
