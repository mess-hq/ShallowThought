//! Foreground execution on Linux and macOS. A process group lets us stop
//! the toolchain and its children together without interpreting saved argv.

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

use super::{Inputs, evaluate::Step};

pub(super) const LIMIT: usize = 64 * 1024;
pub(super) const BUDGET: Duration = Duration::from_secs(300);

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Capture {
    pub status: Status,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub(super) struct Local<'a> {
    home: TempDir,
    path: OsString,
    deadline: Instant,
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
            cancel,
        })
    }

    pub fn invoke(&self, inputs: &Inputs, step: Step) -> Capture {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = self
            .execute(inputs, step, &mut stdout, &mut stderr)
            .unwrap_or_else(|err| Status::Io(err.to_string()));
        Capture {
            status,
            stdout,
            stderr,
        }
    }

    fn stop(&self) -> Option<Status> {
        if self.cancel.load(Ordering::Relaxed) {
            Some(Status::Cancelled)
        } else if Instant::now() >= self.deadline {
            Some(Status::Timeout)
        } else {
            None
        }
    }

    fn execute(
        &self,
        inputs: &Inputs,
        step: Step,
        stdout: &mut Vec<u8>,
        stderr: &mut Vec<u8>,
    ) -> io::Result<Status> {
        if let Some(status) = self.stop() {
            return Ok(status);
        }
        // Each invocation sees a fresh copy. Only the disposable tool cache
        // in HOME is shared across invocations of this one experiment.
        let scratch = tempfile::tempdir_in(&self.home)?;
        let dir = scratch.path();
        fs::write(dir.join("evaluate.sh"), &inputs.launcher)?;
        if step != Step::Version {
            let implementation = match step {
                Step::Candidate | Step::CandidateTime => &inputs.candidate,
                _ => &inputs.baseline,
            };
            fs::write(dir.join("implementation"), implementation)?;
            fs::write(dir.join("evaluator"), &inputs.evaluator)?;
            fs::write(dir.join("contract.json"), &inputs.contract)?;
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
        if let Some(status) = self.stop() {
            return Ok(status);
        }
        self.supervise(&mut command, stdout, stderr)
    }

    fn supervise(
        &self,
        command: &mut Command,
        stdout: &mut Vec<u8>,
        stderr: &mut Vec<u8>,
    ) -> io::Result<Status> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let pid = Pid::from_child(&child);
        let reason = self.monitor(&mut child, pid, stdout, stderr);

        // NOWAIT keeps the leader's PID reserved until we signal its group.
        // A descendant holding a pipe open must not keep the runner waiting.
        let killed = kill_process_group(pid, Signal::KILL);
        if killed.is_err() && !matches!(reason, Ok(None)) {
            let _ = child.kill();
        }
        let exit = child.wait()?;
        // macOS can return EPERM for a group consisting only of the
        // unreaped leader. Confirm the group is gone before accepting it.
        if let Err(error) = killed
            && error != Errno::SRCH
            && test_kill_process_group(pid) != Err(Errno::SRCH)
        {
            return Err(io::Error::other(format!(
                "cannot stop evaluator group: {error}"
            )));
        }
        if let Some(reason) = reason? {
            return Ok(reason);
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
    ) -> io::Result<Option<Status>> {
        let mut out = nonblocking(child.stdout.take())?;
        let mut err = nonblocking(child.stderr.take())?;
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        loop {
            let done = waitid(WaitId::Pid(pid), options)?.is_some();
            let overflow = drain(&mut out, stdout)? | drain(&mut err, stderr)?;
            if overflow {
                return Ok(Some(Status::OutputLimit));
            }
            if let Some(stop) = self.stop() {
                return Ok(Some(stop));
            }
            if done {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn nonblocking<T: AsFd>(pipe: Option<T>) -> io::Result<T> {
    let pipe = pipe.ok_or_else(|| io::Error::other("missing evaluator pipe"))?;
    fcntl_setfl(&pipe, fcntl_getfl(&pipe)? | OFlags::NONBLOCK)?;
    Ok(pipe)
}

fn drain(pipe: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<bool> {
    let remaining = LIMIT + 1 - bytes.len();
    match pipe.take(remaining as u64).read_to_end(bytes) {
        Err(error) if error.kind() != io::ErrorKind::WouldBlock => return Err(error),
        _ => {}
    }
    let overflow = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    Ok(overflow)
}

pub(super) fn search_path() -> OsString {
    std::env::var_os("PATH").unwrap_or_default()
}

fn tools(path: &OsStr) -> io::Result<Vec<PathBuf>> {
    // Each step changes directory. Empty and relative entries would resolve
    // there, and some /bin/sh implementations parse '%' as a PATH directive.
    let dirs: Vec<_> = std::env::split_paths(path).collect();
    if path.as_bytes().contains(&b'%') || dirs.iter().any(|dir| !dir.is_absolute()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PATH must contain only absolute directories without empty entries or '%'",
        ));
    }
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
        hash.update(binary.finalize());
    }
    Ok(super::bundle::digest(&hash.finalize()))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;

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
                "fail" => std::process::exit(7),
                _ => panic!("unexpected mode"),
            }
            return;
        }

        let cancel = AtomicBool::new(false);
        for (mode, expected) in [
            ("fail", Status::Exit(7)),
            ("flood", Status::OutputLimit),
            ("parent", Status::Timeout),
        ] {
            let local = Local::new(&cancel, Instant::now() + Duration::from_secs(2)).unwrap();
            let (mut stdout, mut stderr) = (vec![], vec![]);
            let status = local
                .supervise(
                    helper(mode).current_dir(local.home.path()),
                    &mut stdout,
                    &mut stderr,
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
