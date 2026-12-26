//! A test double for the host boundary. "Compiling" copies the source and the
//! "artifact" is a shell script, so every record it yields says `simulated`.
//! It confines nothing and proves nothing about isolation.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::Pid;
use tempfile::TempDir;

use super::super::admission::{InvalidAttempt, Pins, Refusal};
use super::super::artifact::Artifact;
use super::super::backend::{Backend, Event, Launch, PROGRAM, Usage, group_gone};
use super::super::runner::Runner;
use super::super::toolchain::Toolchain;
use super::super::{BuildRequest, Built, Control, Ran, RunRequest};
use super::limits;
use crate::experiment::bundle::digest;
use crate::experiment::execution::diagnostics::{Boundary, Diagnostics};
use crate::experiment::execution::{Limits, Mode, Phase, Record};

/// A first line `#compile <commands>` acts as the compiler, `#link` as the
/// linker. The rest is the program.
const TOOL: &str = r##"
while read -r word action || [ -n "$word" ]; do
    if [ "$word" = "#$tool" ]; then eval "$action"; fi
done < evaluator.go
"##;

type Hook = Box<dyn Fn(Event<'_>)>;

#[derive(Default)]
pub(super) struct Double {
    pub launches: Cell<usize>,
    pub hook: RefCell<Option<Hook>>,
    /// The phase this host cannot confine.
    pub missing: Cell<Option<Phase>>,
    /// Report every group as still present.
    pub stuck: Cell<bool>,
    /// Let five more bytes reach scratch while the group is being stopped.
    pub late: Cell<bool>,
    writable: RefCell<PathBuf>,
    pub usage: Cell<Option<Usage>>,
    pub unmeasurable: Cell<bool>,
    /// The first launch whose launcher stops before its program.
    pub unlaunched: Cell<Option<usize>>,
    /// Nobody can tell the program from its launcher.
    pub unidentified: Cell<bool>,
}

impl Backend for Double {
    fn mode(&self) -> Mode {
        Mode::Simulated
    }

    fn policy(&self) -> String {
        "double-1".into()
    }

    fn preflight(&self, phase: Phase, _: &Path, _: &Control<'_>) -> Result<Boundary, Refusal> {
        if self.missing.get() == Some(phase) {
            return Err(Refusal::Enforcement(format!("no control for {phase:?}")));
        }

        // Nothing is held, so nothing is listed.
        Ok(Boundary::default())
    }

    fn command(&self, launch: &Launch<'_>) -> io::Result<Command> {
        // What a real boundary would be built from has to be complete.
        assert!(launch.writable.starts_with(launch.dir.canonicalize()?));
        assert!(launch.dir.join(PROGRAM).is_file() && launch.writable.is_file());
        assert_eq!(launch.library.is_some(), launch.phase == Phase::Build);
        assert_eq!(launch.memory_bytes, 64 << 20);
        self.launches.set(self.launches.get() + 1);
        self.writable.replace(launch.writable.into());
        let mut command = Command::new("/bin/sh");
        command.arg(Path::new(".").join(PROGRAM)).args(launch.args);
        Ok(command)
    }

    fn reached(&self, _: Pid) -> io::Result<bool> {
        if self.unidentified.get() {
            return Err(io::Error::other("no process information"));
        }

        let launches = self.launches.get();
        Ok(self.unlaunched.get().is_none_or(|first| launches < first))
    }

    fn usage(&self, _: Pid) -> io::Result<Option<Usage>> {
        if self.unmeasurable.get() {
            return Err(io::Error::other("no accounting"));
        }

        Ok(self.usage.get())
    }

    fn confirm(&self, killed: Result<(), Errno>, group: Pid) -> io::Result<()> {
        group_gone(killed, group)?;

        if self.late.get() {
            let mut scratch = fs::OpenOptions::new()
                .append(true)
                .open(&*self.writable.borrow())?;
            scratch.write_all(b"late\n")?;
        }

        if self.stuck.get() {
            return Err(io::Error::other("the group is still present"));
        }

        Ok(())
    }

    fn observe(&self, event: Event<'_>) {
        if let Some(hook) = &*self.hook.borrow() {
            hook(event);
        }
    }
}

/// A runner over the double, with everything a caller would hold.
pub(super) struct Bench {
    pub runner: Runner<Double>,
    pub pins: Pins,
    pub cancel: Arc<AtomicBool>,
    pub limits: Limits,
    pub deadline: Instant,
    pub root: TempDir,
}

impl Bench {
    /// Review exactly these sources.
    pub fn new(sources: &[&str]) -> Self {
        Self::at(tempfile::tempdir().unwrap(), sources)
    }

    /// Let the outer test own the tree even if the runner process dies.
    pub fn at(root: TempDir, sources: &[&str]) -> Self {
        let tools = root.path().join("toolchain");
        fs::create_dir_all(tools.join("std")).unwrap();
        fs::write(tools.join("VERSION"), "double-go-1\n").unwrap();
        fs::write(tools.join("std/fmt.a"), "archive").unwrap();

        for (tool, output) in [
            ("compile", "/bin/cat evaluator.go > main.a"),
            ("link", "/bin/cat main.a > linked"),
        ] {
            let script = format!("tool={tool}\n{TOOL}{output}\n");
            fs::write(tools.join(tool), script).unwrap();
        }

        let reviewed: BTreeSet<_> = sources.iter().map(|s| digest(s.as_bytes())).collect();
        let toolchain = Toolchain::open(&tools).unwrap();
        let runner = Runner::new(Double::default(), toolchain, reviewed, root.path()).unwrap();
        Self {
            pins: runner.installed(),
            runner,
            cancel: Arc::default(),
            limits: limits(),
            deadline: Instant::now() + Duration::from_secs(60),
            root,
        }
    }

    pub fn launches(&self) -> usize {
        self.runner.backend().launches.get()
    }

    /// Request cancellation as soon as the program has written a whole line.
    pub fn cancel_on_output(&self) {
        let cancel = Arc::clone(&self.cancel);
        self.hook(move |event| {
            if matches!(event, Event::Output(bytes) if bytes.ends_with(b"\n")) {
                cancel.store(true, Ordering::Relaxed);
            }
        });
    }

    pub fn hook(&self, hook: impl Fn(Event<'_>) + 'static) {
        self.runner.backend().hook.replace(Some(Box::new(hook)));
    }

    pub fn build(&mut self, attempt: &str, source: &str) -> Built {
        let sha256 = digest(source.as_bytes());
        self.build_as(attempt, source.as_bytes(), &sha256)
    }

    pub fn build_as(&mut self, attempt: &str, source: &[u8], sha256: &str) -> Built {
        let request = BuildRequest {
            attempt,
            source,
            source_sha256: sha256,
            pins: &self.pins,
            limits: self.limits,
        };
        let control = Control {
            cancel: &self.cancel,
            deadline: self.deadline,
        };
        let built = self.runner.build(&request, &control).unwrap();
        admissible(&built.record, &built.evidence);
        built
    }

    pub fn artifact(&mut self, attempt: &str, source: &str) -> Artifact {
        let built = self.build(attempt, source);
        let ending = super::ending(&built.record);
        built.artifact.unwrap_or_else(|| panic!("{ending:?}"))
    }

    pub fn run(&mut self, attempt: &str, artifact: &Artifact, input: &str) -> Ran {
        self.run_as(attempt, artifact, input, |_| {}).unwrap()
    }

    /// Run after the caller has changed what the request claims.
    pub fn run_as(
        &mut self,
        attempt: &str,
        artifact: &Artifact,
        input: &str,
        change: impl FnOnce(&mut Claims),
    ) -> Result<Ran, InvalidAttempt> {
        let mut claims = Claims {
            build: artifact.build().into(),
            source_sha256: artifact.source_sha256().into(),
            artifact_sha256: artifact.sha256().into(),
            input_sha256: digest(input.as_bytes()),
        };
        change(&mut claims);
        let request = RunRequest {
            attempt,
            artifact,
            build: &claims.build,
            source_sha256: &claims.source_sha256,
            artifact_sha256: &claims.artifact_sha256,
            input: input.as_bytes(),
            input_sha256: &claims.input_sha256,
            pins: &self.pins,
            limits: self.limits,
        };
        let control = Control {
            cancel: &self.cancel,
            deadline: self.deadline,
        };
        let ran = self.runner.run(&request, &control)?;
        admissible(&ran.record, &ran.evidence);
        Ok(ran)
    }

    /// Private files the runner still holds, apart from sealed artifacts.
    pub fn leftovers(&self) -> usize {
        fs::read_dir(self.runner.home())
            .unwrap()
            .filter(|entry| !entry.as_ref().unwrap().path().join("artifact").exists())
            .count()
    }
}

/// The checker discards evidence that fails either of these, so whatever the
/// runner reports has to pass both.
#[track_caller]
fn admissible(record: &Record, evidence: &Diagnostics) {
    let read = Record::decode(&record.encode().unwrap()).unwrap();
    assert_eq!(&read, record);
    assert!(evidence.agree(record), "{record:?}\n{evidence:?}");
}

/// What a run request says about its handle and input.
pub(super) struct Claims {
    pub build: String,
    pub source_sha256: String,
    pub artifact_sha256: String,
    pub input_sha256: String,
}
