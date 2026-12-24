//! The joint acceptance of the isolated runner and the checker. A host owns
//! the assignment, the runner executes it and the checker judges the exact
//! bytes that the runner wrote. No command reaches any of this.

mod assignment;
mod decisions;
mod integrity;
mod readings;

use std::fs;
use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use serde_json::Value;
use thiserror::Error;

use super::super::admission::{InvalidAttempt, Pins};
use super::super::artifact::Artifact;
use super::super::backend::{Backend, Event};
use super::super::record::{Limits, Mode};
use super::super::runner::Runner;
use super::super::{self as isolated, BuildRequest, RunRequest};
use super::double::{Bench, Double};
use crate::experiment::bundle::digest;
use crate::experiment::controls::{
    self, Activity, Evidence, Finding, Ledger, PhaseLimits, Record, Replay, Request, render, replay,
};
use assignment::Control;

/// Why an exchange has no result. None of these is a verdict.
#[derive(Debug, Error)]
enum Failed {
    #[error(transparent)]
    Controls(#[from] controls::Error),
    #[error(transparent)]
    Attempt(#[from] InvalidAttempt),
    #[error("cannot encode the record: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("no program from this build is at hand")]
    Handle,
    #[error("an earlier program could not be disposed of")]
    Closed,
}

/// The evidence stays valid if the program could not be disposed of.
struct Exchange {
    bytes: Vec<u8>,
    live: Replay,
    disposed: io::Result<()>,
}

/// Owns the runner, the source and the clock. It learns which attempt comes
/// next and with what input, never what a control is called or expects.
struct Host<B> {
    runner: Runner<B>,
    source: String,
    pins: Pins,
    build: Limits,
    run: Limits,
    cancel: Arc<AtomicBool>,
    /// One for the whole exchange, whatever each phase may take.
    deadline: Instant,
    built: Option<(String, Artifact)>,
    closed: bool,
    /// Copies of what the checker was given, in the order of dispatch.
    sent: Vec<(String, Vec<u8>)>,
}

impl<B: Backend> Host<B> {
    fn over(runner: Runner<B>, source: &str, limits: [Limits; 2], deadline: Instant) -> Self {
        let [build, run] = limits;
        Self {
            pins: runner.installed(),
            runner,
            source: source.into(),
            build,
            run,
            cancel: Arc::default(),
            deadline,
            built: None,
            closed: false,
            sent: vec![],
        }
    }

    /// Freeze these controls for this host's program, then carry them out.
    fn submit(&mut self, controls: &[Control], prefix: &str) -> Result<Exchange, Failed> {
        let program = ("double", self.source.as_str());
        let evidence = assignment::freeze(controls, self.selection(), program, prefix)?;
        self.exchange(evidence, &mut Ledger::default())
    }

    /// The complete host selection, to be frozen before the first dispatch.
    fn selection(&self) -> controls::Pins {
        controls::Pins {
            mode: match self.runner.backend().mode() {
                Mode::Simulated => controls::Mode::Simulated,
                Mode::ReviewedFixture => controls::Mode::ReviewedFixture,
                Mode::Isolated => controls::Mode::Isolated,
            },
            runner: self.pins.runner.clone(),
            toolchain: self.pins.toolchain.clone(),
            policy: self.pins.policy.clone(),
            build: requested(&self.build),
            run: requested(&self.run),
        }
    }

    fn exchange(&mut self, evidence: Evidence, ledger: &mut Ledger) -> Result<Exchange, Failed> {
        if self.closed {
            return Err(Failed::Closed);
        }

        // One bad ID anywhere means that nothing starts, not even the build.
        for attempt in evidence.attempts() {
            self.runner.unused(attempt)?;
        }

        let result = evidence.submit(ledger, |request, input| self.dispatch(request, input));

        let disposed = match self.built.take() {
            Some((_, artifact)) => artifact.dispose(),
            None => Ok(()),
        };

        self.closed = disposed.is_err();
        let (bytes, live) = result?;
        Ok(Exchange {
            bytes,
            live,
            disposed,
        })
    }

    fn dispatch(&mut self, request: Request<'_>, input: Option<&str>) -> Result<Vec<u8>, Failed> {
        let control = isolated::Control {
            cancel: &self.cancel,
            deadline: self.deadline,
        };

        let record = match input.zip(request.input_sha256) {
            None => {
                let built = self.runner.build(
                    &BuildRequest {
                        attempt: request.attempt,
                        source: self.source.as_bytes(),
                        source_sha256: request.source_sha256,
                        pins: &self.pins,
                        limits: self.build,
                    },
                    &control,
                )?;
                self.built = built
                    .artifact
                    .map(|artifact| (request.attempt.into(), artifact));
                built.record
            }
            Some((input, input_sha256)) => {
                let (build, artifact) = self.built.as_ref().ok_or(Failed::Handle)?;
                let ran = self.runner.run(
                    &RunRequest {
                        attempt: request.attempt,
                        artifact,
                        build,
                        source_sha256: request.source_sha256,
                        artifact_sha256: request.artifact.ok_or(Failed::Handle)?,
                        input: input.as_bytes(),
                        input_sha256,
                        pins: &self.pins,
                        limits: self.run,
                    },
                    &control,
                )?;
                ran.record
            }
        };

        let bytes = record.encode()?;
        self.sent.push((request.attempt.into(), bytes.clone()));
        Ok(bytes)
    }
}

impl Host<Double> {
    /// A simulated host that reviews exactly this program.
    fn simulated(source: &str) -> (Self, tempfile::TempDir) {
        let bench = Bench::new(&[source]);
        let limits = [bench.limits; 2];
        let host = Self::over(bench.runner, source, limits, bench.deadline);
        (host, bench.root)
    }

    fn hook(&self, hook: impl Fn(Event<'_>) + 'static) {
        self.runner.backend().hook.replace(Some(Box::new(hook)));
    }

    fn launches(&self) -> usize {
        self.runner.backend().launches.get()
    }

    fn dispatched(&self) -> Vec<&str> {
        self.sent.iter().map(|(id, _)| id.as_str()).collect()
    }
}

fn requested(limits: &Limits) -> PhaseLimits {
    PhaseLimits {
        wall_ms: limits.wall_ms.get(),
        cpu_ms: limits.cpu_ms.get(),
        memory_bytes: limits.memory_bytes.get(),
        scratch_bytes: limits.scratch_bytes.get(),
        processes: limits.processes.get(),
        stdout_bytes: limits.stdout_bytes.get(),
        stderr_bytes: limits.stderr_bytes.get(),
    }
}

/// A finished exchange, reopened by somebody who has only the file and its
/// digest. The runner, its files and the first copy are gone by then.
struct Reopened {
    /// The decision on arrival, then the one from the copy.
    replays: [Replay; 2],
    saved: Value,
}

impl Reopened {
    fn from<B: Backend>(host: Host<B>, exchange: Exchange) -> Self {
        exchange.disposed.unwrap();
        let sent = host.sent;
        let trusted = digest(&exchange.bytes);
        let first = tempfile::tempdir().unwrap();
        let clean = tempfile::tempdir().unwrap();
        fs::write(first.path().join("saved"), &exchange.bytes).unwrap();
        drop(host.runner);
        fs::copy(first.path().join("saved"), clean.path().join("copy")).unwrap();
        drop((first, exchange.bytes));

        let bytes = fs::read(clean.path().join("copy")).unwrap();
        let again = replay(&bytes, &trusted).unwrap();
        let saved: Value = serde_json::from_slice(&bytes).unwrap();

        for (attempt, bytes) in &sent {
            let entry = &saved["captures"][attempt]["recorded"];
            assert_eq!(entry["raw"].as_str().unwrap().as_bytes(), bytes);
            assert_eq!(entry["sha256"], digest(bytes));
        }

        let recorded = saved["captures"].as_object().unwrap().values();
        let recorded = recorded.filter(|entry| entry.get("recorded").is_some());
        assert_eq!(recorded.count(), sent.len());
        let replays = [exchange.live, again];
        let [live, again] = &replays;
        assert_eq!(finding(live).judgments, finding(again).judgments);
        assert_eq!(finding(live).decisive, finding(again).decisive);
        assert_eq!(screen(live), screen(again));
        Self { replays, saved }
    }
}

/// Every exchange here has one program.
fn finding(replay: &Replay) -> &Finding {
    let [finding] = &replay.findings[..] else {
        panic!("expected one program");
    };
    finding
}

fn screen(replay: &Replay) -> String {
    render("exchange", replay, "again")
}

fn build(replay: &Replay) -> &Record {
    recorded(&replay.observations[&finding(replay).program].build)
}

fn trial<'a>(replay: &'a Replay, case: &str) -> &'a Record {
    recorded(&replay.observations[&finding(replay).program].runs[case])
}

fn recorded(activity: &Activity) -> &Record {
    let Activity::Recorded(record, _) = activity else {
        panic!("{}", activity.reason());
    };
    record
}
