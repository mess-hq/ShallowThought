//! Build and run the pinned programs with an installed Go, on request only.
//!
//! These sources are reviewed and trusted. The supervisor bounds time and
//! output and stops descendants. It is no sandbox, so nothing that a model
//! wrote for someone else's plan may come through here.

mod output;

use std::ffi::OsString;
use std::fs;
use std::io::{Seek, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::super::bundle::digest;
use super::super::controls::{Delivery, Execution, IoFailure, Pins, Request};
use super::super::execution::{Cleanup, Limits, Mode, Status};
use super::super::process::{self, BUDGET, LIMIT, Local, Running, search_dirs, search_path};
use super::{Error, Result};
use output::{Lost, Output, cause};

const BUILD: Duration = Duration::from_secs(120);
const RUN: Duration = Duration::from_secs(5);
/// No program sees which variant it is.
const SOURCE: &str = "program.go";

const BUILD_ARGS: [&str; 5] = ["build", "-trimpath", "-o", "program", SOURCE];
const GO_ENV: [(&str, &str); 7] = [
    ("GOENV", "off"),
    ("GOWORK", "off"),
    ("GOTOOLCHAIN", "local"),
    ("GO111MODULE", "off"),
    ("GOPROXY", "off"),
    ("GOTELEMETRY", "off"),
    ("CGO_ENABLED", "0"),
];
const RECIPE_SHA256: &str = "2cb679c9c49f9af8db9fd03191ae7c0c6f019d424e3e10bb9c513d276f51b2c3";

pub(super) struct Go {
    root: TempDir,
    go: PathBuf,
    path: OsString,
    deadline: Instant,
    cancel: AtomicBool,
    built: Option<PathBuf>,
    pub cleanup_error: Option<Error>,
    finish: fn(&mut Local, Running) -> std::result::Result<process::Capture, Lost>,
}

impl Go {
    pub fn find() -> Result<Self> {
        let path = search_path();
        let go = search_dirs(&path)?
            .into_iter()
            .map(|dir| dir.join("go"))
            .find(|file| file.is_file())
            .ok_or(Error::NoGo)?;
        Self::new(go, path, Instant::now() + BUDGET)
    }

    fn new(go: PathBuf, path: OsString, deadline: Instant) -> Result<Self> {
        Ok(Self {
            root: super::super::private_dir(&std::env::temp_dir())?,
            go,
            path,
            deadline,
            cancel: AtomicBool::new(false),
            built: None,
            cleanup_error: None,
            finish: |local, running| local.finish(running).map_err(Lost::from),
        })
    }

    pub fn pins(&mut self) -> Result<Pins> {
        verify_build_settings(&BUILD_ARGS, &GO_ENV)?;
        let root = self.root.path().to_owned();
        let version = self.tool(&["version"], &root, RUN);

        if let Some(error) = self.cleanup_error.take() {
            return Err(error);
        }

        let text = std::str::from_utf8(&version.stdout).map_err(|_| Error::NoGo)?;

        if !version.clean() || text.trim().is_empty() {
            return Err(Error::NoGo);
        }

        Ok(selected(text.trim()))
    }

    /// Only the temporary directory in this process can supply the executable.
    /// Verify its bytes again before each use. Nothing saved is a handle.
    pub fn dispatch(&mut self, pins: &Pins, request: Request<'_>, data: &str) -> Result<Delivery> {
        if self.cleanup_error.is_some() {
            return Err(Error::Invalid("dispatch after uncertain cleanup"));
        }

        let Some(input) = request.input_sha256 else {
            if digest(data.as_bytes()) != request.source_sha256 {
                return Err(Error::Drift);
            }

            let (build, artifact) = self.build(data);
            return build.encode(pins, request, artifact);
        };

        let built = self.built.take().ok_or(Error::Invalid("build handle"))?;
        let artifact = request.artifact.ok_or(Error::Drift)?;

        if digest(data.as_bytes()) != input {
            return Err(Error::Drift);
        }

        // An unreadable file leaves this trial incomplete. Each later trial
        // still has to verify the bytes against the original build.
        let run = match artifact_digest(&built) {
            Ok(hash) if hash == artifact => self.bounded(&built, data, RUN),
            Ok(_) => return Err(Error::Drift),
            Err(error) => Output::refused(IoFailure::VerifyArtifact(cause(&error))),
        };

        self.built = Some(built);
        run.encode(pins, request, Some(artifact.to_owned()))
    }

    fn build(&mut self, source: &str) -> (Output, Option<String>) {
        self.built = None;

        let prepare = || {
            let dir = tempfile::tempdir_in(self.root.path())?.keep();
            fs::write(dir.join(SOURCE), source)?;
            Ok::<_, std::io::Error>(dir)
        };

        let dir = match prepare() {
            Ok(dir) => dir,
            Err(error) => {
                let failed = IoFailure::PrepareBuild(cause(&error));
                return (Output::refused(failed), None);
            }
        };

        let mut output = self.tool(&BUILD_ARGS, &dir, BUILD);

        if !output.clean() {
            return (output, None);
        }

        let artifact = match artifact_digest(&dir) {
            Ok(hash) => hash,
            Err(error) => {
                output.status = Status::IoError;
                output.code = None;
                output.io = Some(IoFailure::ReadArtifact(cause(&error)));
                return (output, None);
            }
        };

        self.built = Some(dir);
        (output, Some(artifact))
    }

    fn tool(&mut self, args: &[&str], dir: &Path, limit: Duration) -> Output {
        let mut command = Command::new(&self.go);
        command
            .args(args)
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", self.root.path())
            .env("TMPDIR", dir);

        command.envs(GO_ENV);
        self.supervise(command.current_dir(dir), "", limit)
    }

    fn bounded(&mut self, built: &Path, input: &str, limit: Duration) -> Output {
        let mut command = Command::new(built.join("program"));

        let empty = match tempfile::tempdir_in(self.root.path()) {
            Ok(empty) => empty,
            Err(error) => return Output::refused(IoFailure::PrepareRun(cause(&error))),
        };

        self.supervise(command.env_clear().current_dir(empty.keep()), input, limit)
    }

    fn supervise(&mut self, command: &mut Command, input: &str, limit: Duration) -> Output {
        let start = Instant::now();

        if start >= self.deadline {
            return Output::not_started(Status::Timeout);
        }

        let deadline = self.deadline.min(start + limit);
        let mut output = self
            .launch(command, input, deadline)
            .unwrap_or_else(|error| Output::refused(IoFailure::PrepareStreams(cause(&error))));
        output.elapsed_ms = millis(start.elapsed());
        output
    }

    fn launch(
        &mut self,
        command: &mut Command,
        input: &str,
        deadline: Instant,
    ) -> std::io::Result<Output> {
        let mut local = Local::in_dir(&self.cancel, deadline, self.root.path(), &self.path)?;
        let mut stdin = tempfile::tempfile_in(local.home())?;
        stdin.write_all(input.as_bytes())?;
        stdin.rewind()?;
        let scratch = tempfile::tempdir_in(local.home())?;

        let running = match local.launch_private(command, scratch, stdin) {
            Ok(running) => running,
            Err(status) => {
                return Ok(Output::captured(
                    process::Capture::stopped(status),
                    Cleanup::NotStarted,
                ));
            }
        };

        match (self.finish)(&mut local, running) {
            Ok(done) => Ok(Output::captured(done, Cleanup::Confirmed)),
            Err(Lost { source, partial }) => {
                // Keep the workspace and diagnostic, but finish recording before
                // returning the error. The ledger will suppress every later call.
                self.root.disable_cleanup(true);
                self.cleanup_error = Some(Error::Cleanup {
                    workspace: self.root.path().to_owned(),
                    source,
                });
                Ok(Output::uncertain(partial))
            }
        }
    }
}

fn artifact_digest(dir: &Path) -> std::io::Result<String> {
    Ok(digest(&fs::read(dir.join("program"))?))
}

fn selected(toolchain: &str) -> Pins {
    // The reviewed-fixture supervisor enforces wall and stream limits only.
    // Report the other policy targets as unenforced, even on a clean exit.
    let limits = |wall| Limits {
        wall_ms: positive(millis(wall)),
        cpu_ms: positive(millis(wall)),
        memory_bytes: positive(1 << 30),
        scratch_bytes: positive(1 << 30),
        processes: positive(64),
        stdout_bytes: positive(LIMIT as u64),
        stderr_bytes: positive(LIMIT as u64),
    };
    Pins {
        mode: Mode::ReviewedFixture,
        runner: "local-fixture-1".into(),
        toolchain: toolchain.into(),
        policy: format!("recipe-{RECIPE_SHA256}-{}ms", millis(BUDGET)),
        build: limits(BUILD),
        run: limits(RUN),
    }
}

fn verify_build_settings(args: &[&str], env: &[(&str, &str)]) -> Result<()> {
    if digest(&serde_json::to_vec(&(args, env))?) != RECIPE_SHA256 {
        return Err(Error::Recipe);
    }

    Ok(())
}

pub(super) fn verify_recorded_recipe(execution: &Execution) -> Result<()> {
    match execution {
        Execution::Real { recipe_sha256, .. } if recipe_sha256 != RECIPE_SHA256 => {
            Err(Error::Recipe)
        }
        Execution::Linked { pins, .. } => {
            let mut expected = selected(&pins.toolchain);

            if pins.mode == Mode::Simulated {
                expected.mode = Mode::Simulated;
            }

            if **pins != expected {
                return Err(Error::Recipe);
            }

            Ok(())
        }
        _ => Ok(()),
    }
}

// Only the constants above get here. Zero would be a mistake in one of them.
fn positive(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).expect("a rehearsal limit is zero")
}

fn millis(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
