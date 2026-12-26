//! The host assigns identities before dispatch. The same walk checks incoming
//! bytes and reopens retained bytes. A skipped slot is never a process record.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::Error;
use super::io::{Delivery, IoFailure, Notes};
use super::record::{Pins, reason};
use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Phase, Record, Status, valid_attempt, valid_hash};
use crate::experiment::{bundle::digest, escape::diagnostic, unique};

#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Index {
    pub pins: Pins,
    pub programs: Vec<Program>,
}

impl Index {
    pub fn attempts(&self) -> impl Iterator<Item = &str> {
        self.programs.iter().flat_map(Program::attempts)
    }

    pub fn check(&self) -> Result<(), Error> {
        self.pins.check()?;
        let mut names = BTreeSet::new();
        let mut attempts = BTreeSet::new();

        if self.programs.is_empty() {
            return Err(Error::Controls("no program".into()));
        }

        for program in &self.programs {
            if program.name.is_empty()
                || !names.insert(&program.name)
                || !valid_hash(&program.source_sha256)
                || program.runs.is_empty()
            {
                return Err(Error::Controls("invalid or repeated program".into()));
            }

            let mut cases = BTreeSet::new();

            for trial in &program.runs {
                if trial.case.is_empty()
                    || !cases.insert(&trial.case)
                    || !valid_hash(&trial.input_sha256)
                    || !valid_hash(&trial.expected_sha256)
                {
                    return Err(Error::Controls("invalid or repeated trial".into()));
                }
            }

            for id in program.attempts() {
                if !valid_attempt(id) || !attempts.insert(id) {
                    return Err(Error::Controls("invalid or repeated attempt".into()));
                }
            }
        }

        Ok(())
    }
}

#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Program {
    pub name: String,
    pub source_sha256: String,
    pub build: String,
    pub runs: Vec<Trial>,
}

impl Program {
    fn attempts(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.build.as_str()).chain(self.runs.iter().map(|r| r.attempt.as_str()))
    }
}

#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Trial {
    pub case: String,
    pub attempt: String,
    pub input_sha256: String,
    pub expected_sha256: String,
}

/// Only the identity of this invocation crosses the host boundary.
/// Case labels, other assignments and answer hashes stay in the index.
#[derive(Clone, Copy, Debug)]
pub(in crate::experiment) struct Request<'a> {
    pub attempt: &'a str,
    pub source_sha256: &'a str,
    pub input_sha256: Option<&'a str>,
    pub artifact: Option<&'a str>,
}

impl Request<'_> {
    fn check(&self, record: &Record) -> Result<(), Error> {
        if record.attempt != self.attempt || record.source_sha256 != self.source_sha256 {
            return Err(Error::Inconsistent(
                "wrong attempt or program source".into(),
            ));
        }

        if (record.phase == Phase::Run) != self.input_sha256.is_some() {
            return Err(Error::Inconsistent("wrong execution phase".into()));
        }

        if record.input_sha256.as_deref() != self.input_sha256 {
            return Err(Error::Inconsistent("wrong case input".into()));
        }

        if record.phase == Phase::Run && record.artifact_sha256.as_deref() != self.artifact {
            return Err(Error::Inconsistent(
                "run used another build artifact".into(),
            ));
        }

        Ok(())
    }
}

/// Preserve the UTF-8 record itself, including any leading or trailing spaces.
/// A nested JSON value would lose those bytes when writing the outer bundle.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub(in crate::experiment) struct Captures(
    #[serde(deserialize_with = "unique::map")] BTreeMap<String, Entry>,
);

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Entry {
    Recorded {
        sha256: String,
        raw: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        io: Option<IoFailure>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runner: Option<Box<Account>>,
    },
    Unstarted {
        because: String,
    },
}

/// A runner's diagnostics stay tied to the one record they describe.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Account {
    record_sha256: String,
    diagnostics: Diagnostics,
}

#[derive(Debug)]
pub(in crate::experiment) enum Activity {
    Recorded(Box<Record>, Box<Notes>),
    Unstarted(String),
}

impl Activity {
    /// For a reader. The runner's own words are quoted and may be cut.
    pub fn reason(&self) -> String {
        let why = self.runner().and_then(|r| r.reason.as_deref());
        let why = why.map(|why| format!(" · {}", diagnostic(why.trim(), 256)));
        self.ending() + &why.unwrap_or_default()
    }

    /// From closed vocabularies alone. Version 2 of the bundle saves a stop
    /// cause in this form, so other words would refuse older evidence.
    fn ending(&self) -> String {
        match self {
            Self::Recorded(record, notes) => match notes.io {
                Some(io) => format!("{} · {io}", reason(record)),
                None => reason(record),
            },
            Self::Unstarted(why) => format!("unstarted · {why}"),
        }
    }

    /// What the runner said about this attempt, if one was involved.
    pub fn runner(&self) -> Option<&Diagnostics> {
        match self {
            Self::Recorded(_, notes) => notes.runner.as_ref(),
            Self::Unstarted(_) => None,
        }
    }
}

#[derive(Debug)]
pub(in crate::experiment) struct Observed {
    pub build: Activity,
    pub runs: BTreeMap<String, Activity>,
}

impl Observed {
    pub fn attempts(&self) -> impl Iterator<Item = &Activity> {
        std::iter::once(&self.build).chain(self.runs.values())
    }
}

pub(in crate::experiment) type Observations = BTreeMap<String, Observed>;

/// One rehearsal can span multiple suites. An unsettled attempt stops all
/// subsequent dispatch, including builds in the following suites.
#[derive(Debug, Default)]
pub(in crate::experiment) struct Ledger {
    pins: Option<Pins>,
    assigned: BTreeSet<String>,
    stopped: Option<String>,
}

impl Ledger {
    pub fn capture<E: From<Error>>(
        &mut self,
        index: &Index,
        mut receive: impl FnMut(Request<'_>, Option<&str>) -> Result<Delivery, E>,
    ) -> Result<(Captures, Observations), E> {
        index.check()?;

        if self.pins.get_or_insert_with(|| index.pins.clone()) != &index.pins {
            return Err(Error::Inconsistent("mixed execution provenance".into()).into());
        }

        for id in index.attempts() {
            if !self.assigned.insert(id.to_owned()) {
                return Err(Error::Inconsistent("repeated attempt".into()).into());
            }
        }

        let mut captures = Captures::default();
        let mut observations = Observations::new();

        for program in &index.programs {
            let request = Request {
                attempt: &program.build,
                source_sha256: &program.source_sha256,
                input_sha256: None,
                artifact: None,
            };
            let build = self.admit(&index.pins, request, None, &mut captures, |req| {
                receive(req, None)
            })?;

            let artifact = match &build {
                Activity::Recorded(b, _) if b.clean() => b.artifact_sha256.as_deref(),
                _ => None,
            };

            let failed = artifact
                .is_none()
                .then(|| format!("build did not succeed ({})", build.ending()));
            let mut runs = BTreeMap::new();

            for trial in &program.runs {
                let request = Request {
                    attempt: &trial.attempt,
                    source_sha256: &program.source_sha256,
                    input_sha256: Some(&trial.input_sha256),
                    artifact,
                };
                let run = self.admit(
                    &index.pins,
                    request,
                    failed.as_deref(),
                    &mut captures,
                    |req| receive(req, Some(&trial.case)),
                )?;
                runs.insert(trial.case.clone(), run);
            }

            observations.insert(program.name.clone(), Observed { build, runs });
        }

        Ok((captures, observations))
    }

    pub fn reopen(&mut self, index: &Index, saved: &Captures) -> Result<Observations, Error> {
        let (rebuilt, observations) = self.capture(index, |request, _| {
            let Some(Entry::Recorded {
                sha256,
                raw,
                io,
                runner,
            }) = saved.0.get(request.attempt)
            else {
                return Err(Error::Inconsistent("missing execution record".into()));
            };

            if digest(raw.as_bytes()) != *sha256 {
                return Err(Error::Inconsistent("changed execution record".into()));
            }

            if runner.as_ref().is_some_and(|r| r.record_sha256 != *sha256) {
                return Err(Error::Inconsistent(
                    "runner diagnostics of another record".into(),
                ));
            }

            Ok(Delivery {
                bytes: raw.as_bytes().to_vec(),
                notes: Notes {
                    io: *io,
                    runner: runner.as_ref().map(|r| r.diagnostics.clone()),
                },
            })
        })?;

        // This also checks every unstarted slot and its exact cause. A
        // missing case is not an interruption, even under a new outer hash.
        if &rebuilt != saved {
            return Err(Error::Inconsistent(
                "unexpected record or missing stop reason".into(),
            ));
        }

        Ok(observations)
    }

    fn admit<E: From<Error>>(
        &mut self,
        pins: &Pins,
        request: Request<'_>,
        failed: Option<&str>,
        captures: &mut Captures,
        receive: impl FnOnce(Request<'_>) -> Result<Delivery, E>,
    ) -> Result<Activity, E> {
        let id = request.attempt.to_owned();

        if let Some(why) = self.stopped.as_deref().or(failed) {
            captures.0.insert(
                id,
                Entry::Unstarted {
                    because: why.into(),
                },
            );
            return Ok(Activity::Unstarted(why.into()));
        }

        let Delivery { bytes, notes } = receive(request)?;
        let sha256 = digest(&bytes);
        let record = pins.admit(&bytes)?;
        request.check(&record)?;
        notes.check(&record)?;

        if record.status == Status::Uncertain {
            self.stopped = Some(format!("cleanup unknown after {}", diagnostic(&id, 128)));
        }

        let raw = String::from_utf8(bytes)
            .map_err(|_| Error::Inconsistent("execution record is not UTF-8".into()))?;
        let entry = Entry::Recorded {
            raw,
            io: notes.io,
            runner: notes.runner.clone().map(|diagnostics| {
                Box::new(Account {
                    record_sha256: sha256.clone(),
                    diagnostics,
                })
            }),
            sha256,
        };
        captures.0.insert(id, entry);
        Ok(Activity::Recorded(Box::new(record), Box::new(notes)))
    }
}
