//! Build and run the pinned programs with an installed Go, on request only.
//!
//! These sources are reviewed and trusted. The supervisor bounds time and
//! output and stops descendants. It is no sandbox, so nothing that a model
//! wrote for someone else's plan may come through here.

use std::ffi::OsString;
use std::fs;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::super::controls::{Capture, Execution, Exit, Limits, Stream};
use super::super::process::{BUDGET, LIMIT, Local, Status, search_dirs, search_path};
use super::{Error, Result};

const BUILD: Duration = Duration::from_secs(120);
const RUN: Duration = Duration::from_secs(5);
/// No program sees which variant it is.
const SOURCE: &str = "program.go";

pub(super) struct Go {
    root: TempDir,
    go: PathBuf,
    path: OsString,
    deadline: Instant,
    cancel: AtomicBool,
}

impl Go {
    pub fn find() -> Result<Self> {
        let path = search_path();
        let go = search_dirs(&path)?
            .into_iter()
            .map(|dir| dir.join("go"))
            .find(|file| file.is_file())
            .ok_or(Error::NoGo)?;
        Ok(Self {
            root: super::super::private_dir(&std::env::temp_dir())?,
            go,
            path,
            deadline: Instant::now() + BUDGET,
            cancel: AtomicBool::new(false),
        })
    }

    pub fn execution(&self) -> Result<Execution> {
        let version = self.tool(&["version"], self.root.path(), RUN);

        match (&version.exit, version.stdout.bytes()) {
            (Exit::Code(0), Some(text)) => Ok(Execution::Real {
                toolchain: String::from_utf8_lossy(text).trim().into(),
                limits: Limits {
                    build_ms: millis(BUILD),
                    run_ms: millis(RUN),
                    total_ms: millis(BUDGET),
                    stream_bytes: LIMIT,
                    not_enforced: ["memory", "CPU share", "network access", "file access"]
                        .map(String::from)
                        .to_vec(),
                },
            }),
            _ => Err(Error::NoGo),
        }
    }

    /// Compile one pinned source on its own. The binary outlives the build.
    pub fn build(&self, source: &str) -> Result<(TempDir, Capture)> {
        let dir = tempfile::tempdir_in(self.root.path())?;
        fs::write(dir.path().join(SOURCE), source)?;
        let args = ["build", "-trimpath", "-o", "program", SOURCE];
        let output = self.tool(&args, dir.path(), BUILD);
        Ok((dir, output))
    }

    /// One record in, one capture out. The child gets no argument, no
    /// environment and an empty working directory.
    pub fn run(&self, built: &TempDir, input: &str) -> Capture {
        self.supervise(&mut Command::new(built.path().join("program")), input, RUN)
    }

    fn tool(&self, args: &[&str], dir: &Path, limit: Duration) -> Capture {
        let mut command = Command::new(&self.go);
        command
            .args(args)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.root.path())
            .env("TMPDIR", dir);

        // The same offline settings as the other local Go examples.
        for (key, value) in [
            ("GOENV", "off"),
            ("GOWORK", "off"),
            ("GOTOOLCHAIN", "local"),
            ("GO111MODULE", "off"),
            ("GOPROXY", "off"),
            ("GOTELEMETRY", "off"),
            ("CGO_ENABLED", "0"),
        ] {
            command.env(key, value);
        }

        self.supervise_in(command.current_dir(dir), "", limit)
    }

    fn supervise(&self, command: &mut Command, input: &str, limit: Duration) -> Capture {
        match tempfile::tempdir_in(self.root.path()) {
            Ok(empty) => {
                self.supervise_in(command.env_clear().current_dir(empty.path()), input, limit)
            }
            Err(error) => Capture::missing(Exit::Stopped(error.kind().to_string())),
        }
    }

    fn supervise_in(&self, command: &mut Command, input: &str, limit: Duration) -> Capture {
        let start = Instant::now();

        if start >= self.deadline {
            return Capture::missing(Exit::NotStarted);
        }

        let deadline = self.deadline.min(start + limit);
        let output = self
            .launch(command, input, deadline)
            .unwrap_or_else(|error| Capture::missing(Exit::Stopped(error.kind().to_string())));
        Capture {
            elapsed_ms: millis(start.elapsed()),
            ..output
        }
    }

    fn launch(
        &self,
        command: &mut Command,
        input: &str,
        deadline: Instant,
    ) -> std::io::Result<Capture> {
        let mut local = Local::in_dir(&self.cancel, deadline, self.root.path(), &self.path)?;
        let mut stdin = tempfile::tempfile_in(local.home())?;
        stdin.write_all(input.as_bytes())?;
        stdin.rewind()?;
        let scratch = tempfile::tempdir_in(local.home())?;

        let running = match local.launch_private(command, scratch, stdin) {
            Ok(running) => running,
            Err(status) => return Ok(Capture::missing(exit(status))),
        };
        let done = local.finish(running)?;
        Ok(Capture {
            exit: exit(done.status),
            elapsed_ms: 0,
            stdout: Stream::new(&done.stdout),
            stderr: Stream::new(&done.stderr),
        })
    }
}

// An output that hit its limit is cut short, so it is no complete response.
fn exit(status: Status) -> Exit {
    match status {
        Status::Exit(code) => Exit::Code(code),
        Status::Timeout => Exit::TimedOut,
        other => Exit::Stopped(other.to_string()),
    }
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}
