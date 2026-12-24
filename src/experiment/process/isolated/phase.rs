//! One attempt at one phase: a private directory, one or two launches against
//! a single budget, then cleanup. The directory outlives an uncertain ending
//! so that somebody can still look at it.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::admission::{Refusal, live, wall};
use super::backend::{Backend, Launch, PROGRAM};
use super::confine::confine;
use super::policy::{ENVIRONMENT, resources};
use super::streams::Streams;
use super::supervise::{Budget, End, settle};
use super::toolchain::file_sha256;
use super::{Control, describe};
use crate::experiment::execution::diagnostics::{self, Boundary, Diagnostics};
use crate::experiment::execution::{Cleanup, Limits, Observation, Phase, Status};
use crate::experiment::private_dir;

/// One program to stage and launch.
pub(super) struct Step<'a> {
    pub name: &'static str,
    pub program: PathBuf,
    /// Checked on the staged copy, so the bytes that run are the bytes named.
    pub sha256: &'a str,
    /// Where the program comes from, should its bytes have changed.
    pub origin: &'static str,
    pub args: Vec<OsString>,
    pub writable: &'static str,
    pub library: Option<&'a Path>,
    pub stdin: Option<File>,
}

/// A request that passed every check, with what was found out on the way.
pub(super) struct Admitted {
    /// As they will be enforced.
    pub limits: Limits,
    pub boundary: Boundary,
}

/// What the record states and what a reviewer needs beside it.
pub(super) struct Outcome {
    pub observation: Observation,
    pub evidence: Diagnostics,
}

pub(super) struct Attempt<'a, B> {
    backend: &'a B,
    control: &'a Control<'a>,
    phase: Phase,
    limits: Limits,
    boundary: Boundary,
    dir: TempDir,
    streams: Streams,
    launches: Vec<diagnostics::Launch>,
    writable: Vec<&'static str>,
    cpu: Option<Duration>,
    span: Option<(Instant, Instant)>,
}

impl<'a, B: Backend> Attempt<'a, B> {
    pub fn open(
        backend: &'a B,
        control: &'a Control<'a>,
        phase: Phase,
        admitted: Admitted,
        home: &Path,
    ) -> io::Result<Self> {
        Ok(Self {
            backend,
            control,
            phase,
            dir: private_dir(home)?,
            streams: Streams::new(&admitted.limits),
            limits: admitted.limits,
            boundary: admitted.boundary,
            launches: vec![],
            writable: vec![],
            cpu: Some(Duration::ZERO),
            span: None,
        })
    }

    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// Add one read-only input for the program.
    pub fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let path = self.dir().join(name);
        fs::write(&path, bytes)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o400))
    }

    /// Run one program to its end. A refusal means that this step launched
    /// nothing. An earlier step of the same phase may have.
    pub fn launch(&mut self, mut step: Step<'_>) -> Result<End, Refusal> {
        let host = |e: io::Error| Refusal::Host(describe(&e));
        self.stage(&step)?;
        let writable = self.scratch(step.writable).map_err(host)?;

        let mut command = self
            .backend
            .command(&Launch {
                phase: self.phase,
                dir: self.dir(),
                args: &step.args,
                writable: &writable,
                library: step.library,
                memory_bytes: self.limits.memory_bytes.get(),
            })
            .map_err(host)?;
        command
            .current_dir(self.dir())
            .env_clear()
            .envs(ENVIRONMENT)
            .stdin(step.stdin.take().map_or_else(Stdio::null, Stdio::from))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let (used, _) = self.used().map_err(host)?;
        let scratch = self.limits.scratch_bytes.get().saturating_sub(used);
        confine(&mut command, resources(scratch)).map_err(host)?;

        live(self.control)?;
        let start = Instant::now();
        let child = command.spawn().map_err(host)?;
        Ok(self.settle(&step, child, start))
    }

    /// Release the phase directory and state what is known.
    pub fn finish(mut self, last: Result<End, Refusal>) -> Outcome {
        let scratch = self.used().ok();
        let left = self.left_behind();
        let launched = self.launched();
        let (mut status, mut code, mut cleanup) = self.conclude(&last);

        let mut reason = match &last {
            Err(refusal) => Some(refusal.to_string()),
            Ok(end @ (End::Unlaunched(_) | End::Io(_) | End::Uncertain(_))) => {
                Some(end.to_string())
            }
            Ok(_) => None,
        };

        let launches = self.launches;

        if cleanup == Cleanup::Unknown {
            self.dir.disable_cleanup(true);
        } else if let Err(e) = self.dir.close() {
            let lost = format!("cannot release scratch: {}", describe(&e));
            reason = Some(match reason {
                Some(earlier) => format!("{earlier}. {lost}"),
                None => lost,
            });
            (status, code, cleanup) = (Status::Uncertain, None, Cleanup::Unknown);
        }

        let observation = if cleanup == Cleanup::NotStarted {
            Observation::refused(status)
        } else {
            Observation {
                status,
                code,
                cleanup,
                truncated: self.streams.truncated(),
                elapsed_ms: self
                    .span
                    .map_or(0, |(start, end)| millis(end.duration_since(start))),
                // One unmeasured launch leaves the whole phase unknown. Without
                // a program there is nothing to measure.
                cpu_ms: self.cpu.filter(|_| launched).map(millis),
                peak_bytes: launches
                    .iter()
                    .filter(|launch| launch.reached != Some(false))
                    .map(|launch| launch.peak_bytes)
                    .reduce(|a, b| Some(a?.max(b?)))
                    .flatten(),
                stdout: self.streams.stdout.bytes,
                stderr: self.streams.stderr.bytes,
            }
        };

        Outcome {
            observation,
            evidence: Diagnostics {
                reason,
                boundary: launched.then_some(self.boundary),
                effective: launched.then_some(self.limits),
                launches,
                scratch_bytes: scratch.map(|(bytes, _)| bytes),
                scratch_allocated: scratch.map(|(_, allocated)| allocated),
                retained: left.filter(|_| cleanup == Cleanup::Unknown),
            },
        }
    }

    fn launched(&self) -> bool {
        diagnostics::launched(&self.launches)
    }

    fn left_behind(&self) -> Option<String> {
        let home = self.dir().parent()?.parent()?;
        let path = self.dir().strip_prefix(home).ok()?;
        Some(path.to_string_lossy().into())
    }

    fn conclude(&self, last: &Result<End, Refusal>) -> (Status, Option<u32>, Cleanup) {
        let (status, code, cleanup) = match last {
            Ok(End::Exit(code)) => (Status::Exit, Some(*code), Cleanup::Confirmed),
            Ok(End::Signal(signal)) => (Status::Signal, Some(*signal), Cleanup::Confirmed),
            Ok(End::Timeout) => (Status::Timeout, None, Cleanup::Confirmed),
            Ok(End::Cpu | End::Memory | End::Scratch) => {
                (Status::ResourceLimit, None, Cleanup::Confirmed)
            }
            Ok(End::Output) => (Status::OutputLimit, None, Cleanup::Confirmed),
            Ok(End::Cancelled) => (Status::Cancelled, None, Cleanup::Confirmed),
            Ok(End::Io(_)) => (Status::IoError, None, Cleanup::Confirmed),
            Ok(End::Unlaunched(_)) => (Status::Unavailable, None, Cleanup::NotStarted),
            Ok(End::Uncertain(_)) => (Status::Uncertain, None, Cleanup::Unknown),
            Err(refusal) => (refusal.status(), None, Cleanup::NotStarted),
        };

        match (self.launched(), cleanup) {
            // The first launch of a build ran and is over. Refusing only the
            // second no longer makes this phase unavailable.
            (true, Cleanup::NotStarted) if status == Status::Unavailable => {
                (Status::IoError, None, Cleanup::Confirmed)
            }
            (true, Cleanup::NotStarted) => (status, None, Cleanup::Confirmed),
            _ => (status, code, cleanup),
        }
    }

    // Launch a fresh copy each time. Hash the copy, not the file it came from.
    fn stage(&self, step: &Step<'_>) -> Result<(), Refusal> {
        let copy = || -> io::Result<String> {
            let path = self.dir().join(PROGRAM);

            if path.try_exists()? {
                fs::remove_file(&path)?;
            }

            fs::copy(&step.program, &path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o500))?;
            file_sha256(&path)
        };

        match copy() {
            Ok(actual) if actual == step.sha256 => Ok(()),
            Ok(_) => Err(Refusal::Changed(step.origin)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Refusal::Changed(step.origin)),
            Err(e) => Err(Refusal::Host(describe(&e))),
        }
    }

    fn scratch(&mut self, name: &'static str) -> io::Result<PathBuf> {
        let path = self.dir().canonicalize()?.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        self.writable.push(name);
        Ok(path)
    }

    // Bytes written and the disk space behind them.
    fn used(&self) -> io::Result<(u64, u64)> {
        /// What the block count of a file is measured in, on any file system.
        const BLOCK: u64 = 512;

        self.writable
            .iter()
            .try_fold((0, 0), |(bytes, disk), name| {
                let meta = fs::symlink_metadata(self.dir().join(name))?;
                Ok((bytes + meta.len(), disk + meta.blocks() * BLOCK))
            })
    }

    fn settle(&mut self, step: &Step<'_>, child: Child, now: Instant) -> End {
        let start = self.span.map_or(now, |(start, _)| start);
        let spent = self.cpu.unwrap_or_default();
        let budget = Budget {
            deadline: self.control.deadline.min(start + wall(&self.limits)),
            cpu: Duration::from_millis(self.limits.cpu_ms.get()).saturating_sub(spent),
            memory_bytes: self.limits.memory_bytes.get(),
        };
        let mut settled = settle(
            self.backend,
            child,
            &budget,
            self.control,
            &mut self.streams,
        );

        // The launcher may quote its arguments back.
        if let End::Unlaunched(reason) = &mut settled.end {
            *reason = reason.replace(&*self.dir().to_string_lossy(), "<phase>");

            if let Some(library) = step.library {
                *reason = reason.replace(&*library.to_string_lossy(), "<library>");
            }
        }

        self.span = Some((start, settled.ended));

        // A launcher that never reached its program measures nothing.
        if settled.reached != Some(false) {
            self.cpu = self
                .cpu
                .zip(settled.usage)
                .map(|(spent, usage)| spent + usage.cpu);
        }

        self.launches.push(diagnostics::Launch {
            program: step.name.into(),
            group: settled.group.as_raw_nonzero().get(),
            reached: settled.reached,
            end: settled.end.to_string(),
            cleanup_ms: millis(settled.cleanup),
            cpu_ms: settled.usage.map(|usage| millis(usage.cpu)),
            peak_bytes: settled.usage.map(|usage| usage.peak_bytes),
        });
        settled.end
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
