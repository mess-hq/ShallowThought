//! The joint acceptance of the isolated runner and the checker. A host owns
//! the assignment, the runner executes it and the checker judges the exact
//! bytes that the runner wrote. No command reaches any of this.

mod assignment;
mod conduct;
mod decisions;
mod integrity;
mod observed;
mod readings;
mod recovery;

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use rustix::process::{WaitId, WaitIdOptions, waitid};
use serde_json::Value;
use thiserror::Error;

use super::super::admission::{InvalidAttempt, Pins};
use super::super::artifact::Artifact;
use super::super::backend::{Backend, Event, Missing};
use super::super::runner::Runner;
use super::super::toolchain::Toolchain;
use super::super::{self as isolated, BuildRequest, RunRequest};
use super::double::{Bench, Double};
use super::pins::TRIAL;
use crate::experiment::bundle::digest;
use crate::experiment::controls::{
    self, Activity, Delivery, Evidence, Finding, Judgment, Ledger, Notes, Replay, Request, render,
    replay,
};
use crate::experiment::execution::{Limits, Record};
use assignment::{Control, ONE, ZERO};

const FAILS: &[u8] = br#"{"checks":[{"name":"positive","status":"fails","observations":["n"]}]}"#;
const HOLDS: &[u8] = br#"{"checks":[{"name":"positive","status":"holds","observations":["n"]}]}"#;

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
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the real exchange is unverified on this host. {0}")]
    Unverified(String),
    #[error("the exchange ran and the program did not meet a control")]
    NotMet,
    #[error("the exchange is saved, but its private files could not be disposed of: {0}")]
    Disposal(String),
    #[error("the evidence does not hold exactly one program")]
    Programs,
    #[error("unusable request. Run examples/isolated-runner/exchange.sh")]
    Usage,
}

/// The evidence stays valid if the program could not be disposed of.
struct Exchange {
    bytes: Vec<u8>,
    live: Replay,
    disposed: io::Result<()>,
}

/// Owns the runner, the source and the clock. While it dispatches it learns
/// which attempt comes next and with what input, never what a control is
/// called or expects.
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
    fn submit(&mut self, controls: &[Control<'_>], prefix: &str) -> Result<Exchange, Failed> {
        let program = ("double", self.source.as_str());
        let evidence = assignment::freeze(controls, self.selection(), program, prefix)?;
        self.exchange(evidence, &mut Ledger::default())
    }

    /// The complete host selection, to be frozen before the first dispatch.
    fn selection(&self) -> controls::Pins {
        controls::Pins {
            mode: self.runner.backend().mode(),
            runner: self.pins.runner.clone(),
            toolchain: self.pins.toolchain.clone(),
            policy: self.pins.policy.clone(),
            build: self.build,
            run: self.run,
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

    fn dispatch(&mut self, request: Request<'_>, input: Option<&str>) -> Result<Delivery, Failed> {
        let control = isolated::Control {
            cancel: &self.cancel,
            deadline: self.deadline,
        };

        let (record, evidence) = match input.zip(request.input_sha256) {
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
                (built.record, built.evidence)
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
                (ran.record, ran.evidence)
            }
        };

        let bytes = record.encode()?;
        self.sent.push((request.attempt.into(), bytes.clone()));
        Ok(Delivery {
            bytes,
            notes: Notes {
                io: None,
                runner: Some(evidence),
            },
        })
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

    /// Let somebody else take the exit status of one launch.
    fn lose(&self, launch: usize) {
        let started = Cell::new(0);
        self.hook(move |event| {
            let Event::Started(pid) = event else {
                return;
            };

            started.set(started.get() + 1);

            if started.get() == launch {
                waitid(WaitId::Pid(pid), WaitIdOptions::EXITED).unwrap();
            }
        });
    }

    fn launches(&self) -> usize {
        self.runner.backend().launches.get()
    }

    fn dispatched(&self) -> Vec<&str> {
        self.sent.iter().map(|(id, _)| id.as_str()).collect()
    }
}

impl Host<Missing> {
    /// Any host without a backend, asked for the reviewed program. The shell
    /// tools behind it only lend the toolchain an identity.
    fn unavailable() -> (Self, tempfile::TempDir) {
        let bench = Bench::new(&[]);
        let toolchain = Toolchain::open(&bench.root.path().join("toolchain")).unwrap();
        let reviewed = [digest(TRIAL.as_bytes())].into();
        let runner = Runner::new(Missing, toolchain, reviewed, bench.root.path()).unwrap();
        let host = Self::over(runner, TRIAL, [bench.limits; 2], bench.deadline);
        (host, bench.root)
    }
}

/// A finished exchange, reopened by somebody who has only a copy of the file
/// and its digest. The runner and its files are gone by then.
struct Reopened {
    /// The decision on arrival, then the one from the copy.
    replays: [Replay; 2],
    saved: Value,
}

impl Reopened {
    fn from<B: Backend>(host: Host<B>, exchange: Exchange) -> Self {
        let first = tempfile::tempdir().unwrap();
        let file = first.path().join("saved");
        fs::write(&file, &exchange.bytes).unwrap();
        Self::at(&file, host, exchange)
    }

    /// The same for an exchange whose host has already saved it. Whatever it
    /// wrote there has to do.
    fn at<B: Backend>(file: &Path, host: Host<B>, exchange: Exchange) -> Self {
        exchange.disposed.unwrap();
        let sent = host.sent;
        let home = host.runner.home().to_string_lossy().into_owned();
        let trusted = digest(&exchange.bytes);
        let clean = tempfile::tempdir().unwrap();
        drop((host.runner, exchange.bytes));
        fs::copy(file, clean.path().join("copy")).unwrap();

        let bytes = fs::read(clean.path().join("copy")).unwrap();
        let again = replay(&bytes, &trusted).unwrap();
        let saved: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(&home));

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

/// One build of this source, one fresh instance per input and both answers
/// right.
#[track_caller]
fn passed(replay: &Replay, source: &str) {
    let build = build(replay);
    assert!(build.clean() && build.artifact_sha256.is_some());
    assert_eq!(build.source_sha256, digest(source.as_bytes()));

    for (case, input, stdout) in [(ZERO, r#"{"n":0}"#, FAILS), (ONE, r#"{"n": 1}"#, HOLDS)] {
        let run = trial(replay, case);
        assert_eq!(finding(replay).judgments[case], Judgment::Matched);
        assert_eq!(run.input_sha256, Some(digest(input.as_bytes())));
        assert_eq!(run.artifact_sha256, build.artifact_sha256);
        assert_eq!(run.source_sha256, build.source_sha256);
        assert_eq!(run.stdout, stdout);
        assert_eq!(run.stderr, b"scratch held 0 bytes");
    }

    let screen = screen(replay);
    assert!(screen.contains("PASSED THE LISTED CONTROLS · 2/2"));
    assert!(screen.contains("Cases met       n-is-0, n-is-1"));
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
