//! The two operations and the order of their checks. A request is admitted,
//! the host proves it can confine the phase, and only then does a workload
//! start. Every outcome, refusals included, ends in one record.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;

use tempfile::{NamedTempFile, TempDir};

use super::admission::{
    self, InvalidAttempt, MAX_INPUT, MAX_SOURCE, Pins, RUNNER, Refusal, effective, live,
};
use super::artifact::{Artifact, Origin};
use super::backend::Backend;
use super::phase::{Admitted, Attempt, Outcome, Step};
use super::supervise::End;
use super::toolchain::{
    COMPILE, IMPORTS, LINK, LINKED, OBJECT, SOURCE, Toolchain, compile_args, link_args,
};
use super::{BuildRequest, Built, Control, Ran, RunRequest, describe};
use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Cleanup, Limits, Observation, Phase, Record, Subject};
use crate::experiment::{bundle::digest, private_dir};

/// Owns every process and private file of its phases, one phase at a time.
pub(super) struct Runner<B> {
    backend: B,
    toolchain: Toolchain,
    reviewed: BTreeSet<String>,
    home: TempDir,
    owner: Arc<()>,
    attempts: BTreeSet<String>,
    /// The attempt whose cleanup is unknown. Nothing launches after it.
    blocked: Option<String>,
}

impl<B: Backend> Runner<B> {
    pub fn new(
        backend: B,
        toolchain: Toolchain,
        reviewed: BTreeSet<String>,
        parent: &Path,
    ) -> io::Result<Self> {
        Ok(Self {
            backend,
            toolchain,
            reviewed,
            home: private_dir(&parent.canonicalize()?)?,
            owner: Arc::new(()),
            attempts: BTreeSet::new(),
            blocked: None,
        })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn home(&self) -> &Path {
        self.home.path()
    }

    /// The attempt that has to be accounted for before anything else may run.
    pub fn blocked(&self) -> Option<&str> {
        self.blocked.as_deref()
    }

    pub fn installed(&self) -> Pins {
        Pins {
            runner: RUNNER.into(),
            toolchain: self.toolchain.identity().into(),
            policy: self.backend.policy(),
        }
    }

    /// Whether an ID can still name an attempt. Asking does not spend it.
    pub fn unused(&self, attempt: &str) -> Result<(), InvalidAttempt> {
        admission::attempt(attempt)?;

        if self.attempts.contains(attempt) {
            return Err(InvalidAttempt);
        }

        Ok(())
    }

    /// Compile and link one source. Only a clean success returns a handle.
    pub fn build(
        &mut self,
        request: &BuildRequest<'_>,
        control: &Control<'_>,
    ) -> Result<Built, InvalidAttempt> {
        self.spend(request.attempt)?;
        let source_sha256 = digest(request.source);
        let result = self
            .admit_build(request, &source_sha256, control)
            .and_then(|admitted| self.compile(request, &source_sha256, admitted, control));
        let (outcome, artifact) = result.unwrap_or_else(|refusal| (refused(&refusal), None));
        // Losing track of the build also loses whatever it produced.
        let artifact = artifact.filter(|_| outcome.observation.clean());
        let subject = Subject {
            phase: Phase::Build,
            mode: self.backend.mode(),
            attempt: request.attempt.into(),
            source_sha256,
            artifact_sha256: artifact.as_ref().map(|artifact| artifact.sha256().into()),
            input_sha256: None,
            runner: request.pins.runner.clone(),
            toolchain: request.pins.toolchain.clone(),
            policy: request.pins.policy.clone(),
            limits: request.limits,
        };
        let (record, evidence) = self.settle(subject, outcome);
        Ok(Built {
            record,
            evidence,
            artifact,
        })
    }

    /// Give one input to a fresh instance of the built program.
    pub fn run(
        &mut self,
        request: &RunRequest<'_>,
        control: &Control<'_>,
    ) -> Result<Ran, InvalidAttempt> {
        self.spend(request.attempt)?;
        let input_sha256 = digest(request.input);
        let outcome = self
            .admit_run(request, &input_sha256, control)
            .and_then(|admitted| self.execute(request, admitted, control))
            .unwrap_or_else(|refusal| refused(&refusal));
        let subject = Subject {
            phase: Phase::Run,
            mode: self.backend.mode(),
            attempt: request.attempt.into(),
            source_sha256: request.artifact.source_sha256().into(),
            artifact_sha256: Some(request.artifact.sha256().into()),
            input_sha256: Some(input_sha256),
            runner: request.pins.runner.clone(),
            toolchain: request.pins.toolchain.clone(),
            policy: request.pins.policy.clone(),
            limits: request.limits,
        };
        let (record, evidence) = self.settle(subject, outcome);
        Ok(Ran { record, evidence })
    }

    // Even a refused attempt spends its ID, so no two records share one.
    fn spend(&mut self, attempt: &str) -> Result<(), InvalidAttempt> {
        self.unused(attempt)?;
        self.attempts.insert(attempt.into());
        Ok(())
    }

    fn admit_build(
        &self,
        request: &BuildRequest<'_>,
        source_sha256: &str,
        control: &Control<'_>,
    ) -> Result<Admitted, Refusal> {
        self.admit(request.pins, control)?;

        if request.source.len() > MAX_SOURCE {
            return Err(Refusal::Size("source"));
        }

        if source_sha256 != request.source_sha256 {
            return Err(Refusal::Digest("source"));
        }

        if std::str::from_utf8(request.source).is_err() {
            return Err(Refusal::Encoding);
        }

        if !self.reviewed.contains(source_sha256) {
            return Err(Refusal::Unreviewed);
        }

        effective(&request.limits, control)?;

        if !self.toolchain.intact().map_err(host)? {
            return Err(Refusal::Changed("toolchain"));
        }

        self.confinable(Phase::Build, &request.limits, control)
    }

    fn admit_run(
        &self,
        request: &RunRequest<'_>,
        input_sha256: &str,
        control: &Control<'_>,
    ) -> Result<Admitted, Refusal> {
        self.admit(request.pins, control)?;

        if request.input.len() > MAX_INPUT {
            return Err(Refusal::Size("input"));
        }

        if input_sha256 != request.input_sha256 {
            return Err(Refusal::Digest("input"));
        }

        let wanted = Origin {
            build: request.build,
            source_sha256: request.source_sha256,
            pins: request.pins,
            owner: &self.owner,
        };
        request
            .artifact
            .admit(&wanted, request.artifact_sha256)
            .map_err(Refusal::Handle)?;
        effective(&request.limits, control)?;
        self.confinable(Phase::Run, &request.limits, control)
    }

    // Checks shared by both phases, cheapest and most decisive first.
    fn admit(&self, pins: &Pins, control: &Control<'_>) -> Result<(), Refusal> {
        if let Some(earlier) = &self.blocked {
            return Err(Refusal::Blocked(earlier.clone()));
        }

        live(control)?;
        pins.check(&self.installed())
    }

    // Preparation used up some of the shared deadline. Narrow the limits last.
    fn confinable(
        &self,
        phase: Phase,
        limits: &Limits,
        control: &Control<'_>,
    ) -> Result<Admitted, Refusal> {
        let boundary = self.backend.preflight(phase, self.home.path(), control)?;
        live(control)?;
        Ok(Admitted {
            limits: effective(limits, control)?,
            boundary,
        })
    }

    fn compile(
        &self,
        request: &BuildRequest<'_>,
        source_sha256: &str,
        admitted: Admitted,
        control: &Control<'_>,
    ) -> Result<(Outcome, Option<Artifact>), Refusal> {
        let mut attempt = self.open(Phase::Build, admitted, control)?;
        attempt.put(SOURCE, request.source).map_err(host)?;
        let imports = self.toolchain.imports().map_err(host)?;
        attempt.put(IMPORTS, imports.as_bytes()).map_err(host)?;

        let library = self.toolchain.library();
        let step = |name, writable, args| Step {
            name,
            program: self.toolchain.program(name),
            sha256: self.toolchain.sha256(name),
            origin: "toolchain",
            args,
            writable,
            library: Some(&library),
            stdin: None,
        };
        let compile = step(COMPILE, OBJECT, compile_args(attempt.dir()));
        let mut last = attempt.launch(compile);

        if last == Ok(End::Exit(0)) {
            last = attempt.launch(step(LINK, LINKED, link_args()));
        }

        let mut artifact = None;

        if last == Ok(End::Exit(0)) {
            let origin = Origin {
                build: request.attempt,
                source_sha256,
                pins: request.pins,
                owner: &self.owner,
            };

            match Artifact::seal(&attempt.dir().join(LINKED), self.home.path(), &origin) {
                Ok(sealed) => artifact = Some(sealed),
                Err(e) => {
                    last = Ok(End::Io(format!(
                        "cannot seal the program: {}",
                        describe(&e)
                    )))
                }
            }
        }

        Ok((attempt.finish(last), artifact))
    }

    fn execute(
        &self,
        request: &RunRequest<'_>,
        admitted: Admitted,
        control: &Control<'_>,
    ) -> Result<Outcome, Refusal> {
        let mut attempt = self.open(Phase::Run, admitted, control)?;
        let last = attempt.launch(Step {
            name: "artifact",
            program: request.artifact.path(),
            sha256: request.artifact.sha256(),
            origin: "artifact",
            args: vec![],
            writable: "scratch",
            library: None,
            stdin: Some(self.input(request.input).map_err(host)?),
        });
        Ok(attempt.finish(last))
    }

    fn open<'a>(
        &'a self,
        phase: Phase,
        admitted: Admitted,
        control: &'a Control<'a>,
    ) -> Result<Attempt<'a, B>, Refusal> {
        Attempt::open(&self.backend, control, phase, admitted, self.home.path()).map_err(host)
    }

    // An open descriptor without a name. The program can read these bytes
    // and has no way to reach or change the file.
    fn input(&self, bytes: &[u8]) -> io::Result<File> {
        let file = NamedTempFile::new_in(&self.home)?;
        fs::write(file.path(), bytes)?;
        File::open(file.path())
    }

    // The one place that finishes a record. An unknown ending blocks here.
    fn settle(&mut self, subject: Subject, outcome: Outcome) -> (Record, Diagnostics) {
        if outcome.observation.cleanup == Cleanup::Unknown {
            self.blocked = Some(subject.attempt.clone());
            self.home.disable_cleanup(true);
        }

        (Record::new(subject, outcome.observation), outcome.evidence)
    }
}

fn host(error: io::Error) -> Refusal {
    Refusal::Host(describe(&error))
}

fn refused(refusal: &Refusal) -> Outcome {
    Outcome {
        observation: Observation::refused(refusal.status()),
        evidence: Diagnostics {
            reason: Some(refusal.to_string()),
            ..Diagnostics::default()
        },
    }
}
