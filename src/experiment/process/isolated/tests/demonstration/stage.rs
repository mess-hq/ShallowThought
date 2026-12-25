//! The host side of the demonstration: the pinned toolchain, the real backend
//! with a barrier inside it and one line of evidence per attempt.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::Pid;
use serde_json::Value;

use super::super::super::admission::{Pins, Refusal};
use super::super::super::artifact::Artifact;
use super::super::super::backend::{Backend, Event, Launch, Usage};
use super::super::super::runner::Runner;
use super::super::super::seatbelt::{Seatbelt, system};
use super::super::super::toolchain::Toolchain;
use super::super::super::{BuildRequest, Built, Control, Ran, RunRequest, describe};
use super::super::pins::reviewed;
use super::super::{CLEAN, at_least_one, ending};
use crate::experiment::bundle::digest;
use crate::experiment::execution::diagnostics::{Boundary, Diagnostics};
use crate::experiment::execution::{Limits, Mode, Phase, Record};

/// Where the pinned Go release may be installed. Nobody can name another.
const DISTRIBUTIONS: [&str; 2] = ["/opt/homebrew/opt/go/libexec", "/usr/local/go"];

type Hook = Box<dyn Fn(Event<'_>)>;

/// The real backend with a barrier inside the supervising loop.
#[derive(Default)]
pub(in super::super) struct Watched {
    /// The only system build that may launch anything, if there is a choice.
    /// This demonstration is how a build gets approved, so it names none.
    approved: Option<&'static str>,
    pub launches: Cell<usize>,
    hook: RefCell<Option<Hook>>,
}

impl Watched {
    pub fn only_on(approved: &'static str) -> Self {
        Self {
            approved: Some(approved),
            ..Self::default()
        }
    }
}

impl Backend for Watched {
    fn mode(&self) -> Mode {
        Seatbelt.mode()
    }

    fn policy(&self) -> String {
        Seatbelt.policy()
    }

    fn preflight(
        &self,
        phase: Phase,
        home: &Path,
        control: &Control<'_>,
    ) -> Result<Boundary, Refusal> {
        if let Some(approved) = self.approved {
            let found = system().map_err(|e| Refusal::Host(describe(&e)))?;

            if found != approved {
                return Err(Refusal::Enforcement(format!(
                    "the boundary was demonstrated on {approved} and this is {found}"
                )));
            }
        }

        Seatbelt.preflight(phase, home, control)
    }

    fn command(&self, launch: &Launch<'_>) -> io::Result<Command> {
        Seatbelt.command(launch)
    }

    fn reached(&self, pid: Pid) -> io::Result<bool> {
        Seatbelt.reached(pid)
    }

    fn usage(&self, pid: Pid) -> io::Result<Option<Usage>> {
        Seatbelt.usage(pid)
    }

    fn confirm(&self, killed: Result<(), Errno>, group: Pid) -> io::Result<()> {
        Seatbelt.confirm(killed, group)
    }

    fn observe(&self, event: Event<'_>) {
        if matches!(event, Event::Started(_)) {
            self.launches.set(self.launches.get() + 1);
        }

        if let Some(hook) = &*self.hook.borrow() {
            hook(event);
        }
    }
}

pub(super) struct Stage {
    pub runner: Runner<Watched>,
    pub pins: Pins,
    pub cancel: Arc<AtomicBool>,
    /// How far away the shared deadline is when a phase is requested.
    pub remaining: Duration,
    next: usize,
}

impl Stage {
    /// Accept the reviewed fixtures alone.
    pub fn new(toolchain: Toolchain, root: &Path) -> Self {
        let reviewed = reviewed();
        let sources: BTreeSet<_> = reviewed.fixtures.into_values().collect();
        Self {
            runner: Runner::new(Watched::default(), toolchain, sources, root).unwrap(),
            pins: reviewed.pins,
            cancel: Arc::default(),
            remaining: Duration::from_secs(120),
            next: 0,
        }
    }

    pub fn hook(&self, hook: impl Fn(Event<'_>) + 'static) {
        self.runner.backend().hook.replace(Some(Box::new(hook)));
    }

    pub fn unhook(&self) {
        self.runner.backend().hook.replace(None);
    }

    pub fn launches(&self) -> usize {
        self.runner.backend().launches.get()
    }

    pub fn build(&mut self, exercise: &str, source: &str, limits: Limits) -> Built {
        self.next += 1;
        let built = self.runner.build(
            &BuildRequest {
                attempt: &format!("build-{}", self.next),
                source: source.as_bytes(),
                source_sha256: &digest(source.as_bytes()),
                pins: &self.pins,
                limits,
            },
            &Control {
                cancel: &self.cancel,
                deadline: Instant::now() + self.remaining,
            },
        );
        let built = built.unwrap();
        show(exercise, &built.record, &built.evidence);
        built
    }

    pub fn artifact(&mut self, exercise: &str, source: &str) -> Artifact {
        let built = self.build(exercise, source, building());
        assert_eq!(ending(&built.record), CLEAN);
        built.artifact.unwrap()
    }

    pub fn run(
        &mut self,
        exercise: &str,
        artifact: &Artifact,
        input: &Value,
        limits: Limits,
    ) -> Ran {
        self.next += 1;
        let input = input.to_string();
        let ran = self.runner.run(
            &RunRequest {
                attempt: &format!("run-{}", self.next),
                artifact,
                build: artifact.build(),
                source_sha256: artifact.source_sha256(),
                artifact_sha256: artifact.sha256(),
                input: input.as_bytes(),
                input_sha256: &digest(input.as_bytes()),
                pins: &self.pins,
                limits,
            },
            &Control {
                cancel: &self.cancel,
                deadline: Instant::now() + self.remaining,
            },
        );
        let ran = ran.unwrap();
        show(exercise, &ran.record, &ran.evidence);
        ran
    }
}

pub(in super::super) fn building() -> Limits {
    Limits {
        wall_ms: at_least_one(60_000),
        cpu_ms: at_least_one(30_000),
        memory_bytes: at_least_one(1 << 30),
        scratch_bytes: at_least_one(32 << 20),
        processes: at_least_one(1),
        stdout_bytes: at_least_one(4096),
        stderr_bytes: at_least_one(4096),
    }
}

pub(in super::super) fn running() -> Limits {
    Limits {
        // A busy host has to reach the CPU limit first.
        wall_ms: at_least_one(30_000),
        cpu_ms: at_least_one(500),
        memory_bytes: at_least_one(64 << 20),
        scratch_bytes: at_least_one(4096),
        processes: at_least_one(1),
        stdout_bytes: at_least_one(256),
        stderr_bytes: at_least_one(256),
    }
}

// The record appears as the exact bytes a consumer would get.
fn show(exercise: &str, record: &Record, evidence: &Diagnostics) {
    let record = String::from_utf8(record.encode().unwrap()).unwrap();
    let evidence = serde_json::to_string(evidence).unwrap();
    println!(r#"{{"exercise":"{exercise}","record":{record},"evidence":{evidence}}}"#);
}

pub(in super::super) fn distribution() -> Option<PathBuf> {
    DISTRIBUTIONS
        .map(PathBuf::from)
        .into_iter()
        .find(|path| path.join("bin/go").is_file())
}

// A trusted step outside both phases. The reviewed `go` command compiles the
// standard library offline into a private cache. The runner then accepts the
// result only if every byte matches the pinned identity.
pub(in super::super) fn prepare(root: &Path) -> Toolchain {
    let distribution = distribution().expect("the pinned Go release is not installed");
    let version = fs::read_to_string(distribution.join("VERSION")).unwrap();
    let release = version.lines().next().unwrap();
    let listed = Command::new(distribution.join("bin/go"))
        .args(["list", "-export", "-trimpath", "-f"])
        .arg("{{if .Export}}{{.ImportPath}}={{.Export}}{{end}}")
        .arg("std")
        .current_dir(root)
        .env_clear()
        .env("GOROOT", &distribution)
        .env("GOCACHE", root.join("cache"))
        .env("GOPATH", root.join("path"))
        .envs([
            ("CGO_ENABLED", "0"),
            ("GOENV", "off"),
            ("GOFLAGS", ""),
            ("GOPROXY", "off"),
            ("GOTOOLCHAIN", "local"),
        ])
        .output()
        .unwrap();
    assert!(
        listed.status.success(),
        "{:?}",
        String::from_utf8_lossy(&listed.stderr)
    );

    let tools = root.join("toolchain");
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("VERSION"), format!("{release}-darwin-arm64\n")).unwrap();

    for tool in ["compile", "link"] {
        let from = distribution.join("pkg/tool/darwin_arm64").join(tool);
        fs::copy(from, tools.join(tool)).unwrap();
    }

    for line in String::from_utf8(listed.stdout).unwrap().lines() {
        let (package, archive) = line.split_once('=').unwrap();
        let to = tools.join("std").join(format!("{package}.a"));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(archive, to).unwrap();
    }

    Toolchain::open(&tools).unwrap()
}
