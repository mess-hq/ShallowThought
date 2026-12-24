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

use super::super::bundle::digest;
use super::super::controls::{Capture, Execution, Exit, Limits, Stream};
use super::super::process::{
    self, BUDGET, LIMIT, Local, Running, Status, search_dirs, search_path,
};
use super::{Error, Result};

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
    finish: fn(&mut Local, Running) -> std::io::Result<process::Capture>,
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
            finish: |local, running| local.finish(running),
        })
    }

    pub fn execution(&mut self) -> Result<Execution> {
        verify_build_settings(&BUILD_ARGS, &GO_ENV)?;
        let root = self.root.path().to_owned();
        let version = self.tool(&["version"], &root, RUN)?;

        match (&version.exit, version.stdout.bytes()) {
            (Exit::Code(0), Some(text)) => Ok(Execution::Real {
                recipe_sha256: RECIPE_SHA256.into(),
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
    pub fn build(&mut self, source: &str) -> Result<(PathBuf, Capture)> {
        // The outer directory owns every workspace until cleanup is confirmed.
        let dir = tempfile::tempdir_in(self.root.path())?.keep();
        fs::write(dir.join(SOURCE), source)?;
        let output = self.tool(&BUILD_ARGS, &dir, BUILD)?;
        Ok((dir, output))
    }

    /// One record in, one capture out. The child gets no argument, no
    /// environment and an empty working directory.
    pub fn run(&mut self, built: &Path, input: &str) -> Result<Capture> {
        self.bounded(built, input, RUN)
    }

    fn tool(&mut self, args: &[&str], dir: &Path, limit: Duration) -> Result<Capture> {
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

    fn bounded(&mut self, built: &Path, input: &str, limit: Duration) -> Result<Capture> {
        let mut command = Command::new(built.join("program"));
        let empty = tempfile::tempdir_in(self.root.path())?.keep();
        self.supervise(command.env_clear().current_dir(empty), input, limit)
    }

    fn supervise(
        &mut self,
        command: &mut Command,
        input: &str,
        limit: Duration,
    ) -> Result<Capture> {
        let start = Instant::now();

        if start >= self.deadline {
            return Ok(Capture::missing(Exit::NotStarted));
        }

        let deadline = self.deadline.min(start + limit);
        let output = self.launch(command, input, deadline)?;
        Ok(Capture {
            elapsed_ms: millis(start.elapsed()),
            ..output
        })
    }

    fn launch(&mut self, command: &mut Command, input: &str, deadline: Instant) -> Result<Capture> {
        let mut local = Local::in_dir(&self.cancel, deadline, self.root.path(), &self.path)?;
        let mut stdin = tempfile::tempfile_in(local.home())?;
        stdin.write_all(input.as_bytes())?;
        stdin.rewind()?;
        let scratch = tempfile::tempdir_in(local.home())?;

        let running = match local.launch_private(command, scratch, stdin) {
            Ok(running) => running,
            Err(status) => return Ok(Capture::missing(exit(status))),
        };

        // Local retains its own scratch on uncertain cleanup. Retain its parent
        // too, and propagate the error through both loops before another launch.
        let done = (self.finish)(&mut local, running).map_err(|source| {
            self.root.disable_cleanup(true);
            Error::Cleanup {
                workspace: self.root.path().to_owned(),
                source,
            }
        })?;
        Ok(Capture {
            exit: exit(done.status),
            elapsed_ms: 0,
            stdout: Stream::new(&done.stdout),
            stderr: Stream::new(&done.stderr),
        })
    }
}

fn verify_build_settings(args: &[&str], env: &[(&str, &str)]) -> Result<()> {
    if digest(&serde_json::to_vec(&(args, env))?) != RECIPE_SHA256 {
        return Err(Error::Recipe);
    }

    Ok(())
}

pub(super) fn verify_recorded_recipe(execution: &Execution) -> Result<()> {
    if let Execution::Real { recipe_sha256, .. } = execution
        && recipe_sha256 != RECIPE_SHA256
    {
        return Err(Error::Recipe);
    }

    Ok(())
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

// A shell reads its script from stdin, so it can stand in for a program and
// say what reached it. No Go and no other tool is involved.
#[cfg(test)]
mod tests {
    use super::*;

    fn shell(deadline: Instant) -> (Go, PathBuf) {
        let go = Go::new("/absent/go".into(), OsString::new(), deadline).unwrap();
        let built = tempfile::tempdir_in(go.root.path()).unwrap();
        std::os::unix::fs::symlink("/bin/sh", built.path().join("program")).unwrap();
        (go, built.keep())
    }

    #[test]
    fn a_program_receives_its_record_and_nothing_else() {
        let (mut go, built) = shell(Instant::now() + BUDGET);
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let output = go
            .run(
                &built,
                "echo $# ${CARGO_MANIFEST_DIR-unset} *; echo note >&2; exit 3",
            )
            .unwrap();
        assert_eq!(output.exit, Exit::Code(3));
        assert_eq!(output.stdout.bytes(), Some(&b"0 unset *\n"[..]));
        assert_eq!(output.stderr.bytes(), Some(&b"note\n"[..]));
    }

    #[test]
    fn a_run_past_any_limit_gives_no_answer() {
        let (mut go, built) = shell(Instant::now() + BUDGET);
        let short = Duration::from_millis(200);
        let spin = go.bounded(&built, "while :; do :; done", short).unwrap();
        assert_eq!((spin.exit, spin.elapsed_ms >= 200), (Exit::TimedOut, true));

        let flood = go
            .run(&built, "while :; do echo xxxxxxxxxxxxxxxx; done")
            .unwrap();
        assert_eq!(flood.exit, Exit::Stopped("output limit exceeded".into()));
        assert_eq!(flood.stdout.bytes().unwrap().len(), LIMIT);

        let (mut spent, built) = shell(Instant::now());
        assert_eq!(
            spent.run(&built, "echo late").unwrap().exit,
            Exit::NotStarted
        );
    }

    #[test]
    fn a_missing_go_leaves_the_real_run_open() {
        let (mut go, _) = shell(Instant::now() + BUDGET);
        assert!(matches!(go.execution(), Err(Error::NoGo)));
        let (_, build) = go.build("package main").unwrap();
        assert!(matches!(build.exit, Exit::Stopped(_)));
    }

    #[test]
    fn a_changed_build_flag_or_go_setting_refuses_the_recipe() {
        verify_build_settings(&BUILD_ARGS, &GO_ENV).unwrap();
        let mut args = BUILD_ARGS;
        args[1] = "-v";
        assert!(matches!(
            verify_build_settings(&args, &GO_ENV),
            Err(Error::Recipe)
        ));
        let mut env = GO_ENV;
        env[0].1 = "changed";
        assert!(matches!(
            verify_build_settings(&BUILD_ARGS, &env),
            Err(Error::Recipe)
        ));
    }

    #[test]
    fn uncertain_cleanup_retains_the_workspace_and_stops_dispatch() {
        use super::super::{DOMAINS, Evidence};

        let (mut go, built) = shell(Instant::now() + BUDGET);
        go.finish = |local, running| {
            // Reap the real shell before simulating a failed group probe.
            local.finish(running)?;
            Err(std::io::Error::other(
                "cannot confirm child process group cleanup",
            ))
        };
        let suite = DOMAINS[0].suite().unwrap();
        let controls = suite.controls().unwrap();
        let mut evidence = Evidence::new(suite, Execution::Simulated).unwrap();
        let mut launches = 0;
        let build = Capture::missing(Exit::Code(0));
        let result = evidence.submit(&controls, "test", b"", build, |_| {
            launches += 1;
            go.run(&built, "echo done")
        });
        drop(go);

        let Err(Error::Cleanup { workspace, source }) = result else {
            panic!("expected an unsettled process group");
        };
        assert!(
            source
                .to_string()
                .contains("cannot confirm child process group cleanup")
        );
        assert_eq!(launches, 1);
        assert!(built.starts_with(&workspace) && built.join("program").is_file());
        fs::remove_dir_all(workspace).unwrap();
    }
}
