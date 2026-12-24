//! What a rehearsal keeps, and the replay that needs nothing else.
//!
//! A saved result is never an input here. Replay first shows that the record
//! is whole and unchanged, then reaches every conclusion again.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use super::Error;
use super::compare::{Finding, Judgment};
use super::suite::{Case, Controls, Suite};
use crate::experiment::bundle::digest;

/// Change this when the same evidence could lead to another conclusion.
const RULE: &str = "evaluator-controls-v2";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Evidence {
    version: u32,
    rule: String,
    suite_sha256: String,
    execution: Execution,
    suite: Suite,
    programs: Vec<Submission>,
}

impl Evidence {
    pub fn new(suite: Suite, execution: Execution) -> Result<Self, Error> {
        Ok(Self {
            version: 1,
            rule: RULE.into(),
            suite_sha256: suite.sha256()?,
            execution,
            suite,
            programs: Vec::new(),
        })
    }

    /// Record one program. `run` receives a single record and nothing that
    /// names the case, its answer or another record. An unsettled child
    /// aborts dispatch before another case can start.
    pub fn submit<E: From<Error>>(
        &mut self,
        controls: &Controls,
        name: &str,
        source: &[u8],
        build: Capture,
        mut run: impl FnMut(&str) -> Result<Capture, E>,
    ) -> Result<(), E> {
        let built = build.exit == Exit::Code(0);
        let mut runs = Vec::new();

        for (id, case) in &controls.cases {
            let output = if built {
                run(&case.input)?
            } else {
                Capture::missing(Exit::NotStarted)
            };

            runs.push(Run {
                case: id.clone(),
                input_sha256: case.input_sha256(),
                expected_sha256: case.expected_sha256()?,
                stdout_sha256: output.stdout.sha256(),
                output,
            });
        }

        self.programs.push(Submission {
            name: name.into(),
            source_sha256: digest(source),
            build,
            runs,
        });
        Ok(())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// Where the outputs came from. The records are synthetic either way.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Execution {
    Real {
        toolchain: String,
        recipe_sha256: String,
        limits: Limits,
    },
    Simulated,
}

/// The bounds one rehearsal applied, and those it did not.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Limits {
    pub build_ms: u64,
    pub run_ms: u64,
    pub total_ms: u64,
    pub stream_bytes: usize,
    pub not_enforced: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    name: String,
    source_sha256: String,
    build: Capture,
    runs: Vec<Run>,
}

impl Submission {
    // Every planned case has one entry, even if it never started. An absent
    // entry means the record was cut, which is no result at all.
    fn check(&self, controls: &Controls) -> Result<(), Error> {
        let refuse = |problem: String| Err(Error::Inconsistent(problem));
        let mut seen = BTreeSet::new();

        for run in &self.runs {
            let at = format!("{} on {}", self.name, run.case);
            let Some(case) = controls.cases.get(&run.case) else {
                return refuse(format!("{at} is not a planned case"));
            };

            if !seen.insert(&run.case) {
                return refuse(format!("{at} is recorded more than once"));
            }

            run.check(case, &at)?;

            run.output.check_build(&self.build, &at)?;
        }

        match controls.cases.keys().find(|id| !seen.contains(id)) {
            Some(id) => refuse(format!("{} on {id} is missing", self.name)),
            None => Ok(()),
        }
    }

    fn judge(&self, controls: &Controls) -> Finding {
        let judgments = self
            .runs
            .iter()
            .filter_map(|run| {
                let case = controls.cases.get(&run.case)?;
                let judgment = Judgment::of(&controls.contract, case, &run.output);
                Some((run.case.clone(), judgment))
            })
            .collect::<BTreeMap<_, _>>();

        Finding::new(&self.name, &self.source_sha256, &controls.cases, judgments)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Run {
    case: String,
    input_sha256: String,
    expected_sha256: String,
    stdout_sha256: String,
    output: Capture,
}

impl Run {
    fn check(&self, case: &Case, at: &str) -> Result<(), Error> {
        for (part, recorded, actual) in [
            ("input", &self.input_sha256, case.input_sha256()),
            (
                "expected answer",
                &self.expected_sha256,
                case.expected_sha256()?,
            ),
            ("output", &self.stdout_sha256, self.output.stdout.sha256()),
        ] {
            if *recorded != actual {
                return Err(Error::Inconsistent(format!(
                    "the {part} of {at} was changed"
                )));
            }
        }

        Ok(())
    }
}

/// One finished or stopped child, with the streams exactly as they arrived.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Capture {
    pub exit: Exit,
    pub elapsed_ms: u64,
    pub stdout: Stream,
    pub stderr: Stream,
}

impl Capture {
    pub fn check_build(&self, build: &Self, at: &str) -> Result<(), Error> {
        if build.exit != Exit::Code(0) && self.exit != Exit::NotStarted {
            return Err(Error::Inconsistent(format!(
                "{at} ran without a successful build"
            )));
        }

        Ok(())
    }

    pub fn missing(exit: Exit) -> Self {
        Self {
            exit,
            elapsed_ms: 0,
            stdout: Stream::new(b""),
            stderr: Stream::new(b""),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Exit {
    Code(i32),
    TimedOut,
    Stopped(String),
    NotStarted,
}

impl fmt::Display for Exit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(status) => write!(f, "exit {status}"),
            Self::TimedOut => f.write_str("the time limit passed"),
            Self::Stopped(reason) => write!(f, "stopped, {reason}"),
            Self::NotStarted => f.write_str("it never started"),
        }
    }
}

/// Raw output. Text stays readable, and other bytes survive as hexadecimal.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Stream {
    Text(String),
    Hex(String),
}

impl Stream {
    pub fn new(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::Text(text.into()),
            Err(_) => Self::Hex(bytes.iter().map(|b| format!("{b:02x}")).collect()),
        }
    }

    /// The output of a program that wrote text.
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Text(text) => Some(text.as_bytes()),
            Self::Hex(_) => None,
        }
    }

    // Tag the form, so text that spells the same digits has another digest.
    fn sha256(&self) -> String {
        match self {
            Self::Text(text) => digest(text.as_bytes()),
            Self::Hex(hex) => digest(format!("hex:{hex}").as_bytes()),
        }
    }
}

/// Conclusions that were reached again from one whole record.
#[derive(Debug)]
pub(in crate::experiment) struct Replay {
    pub suite_sha256: String,
    pub plan_sha256: String,
    pub execution: Execution,
    pub findings: Vec<Finding>,
    pub(super) controls: Controls,
}

/// The caller keeps `trusted` apart from the evidence. A digest that travels
/// with a changed record cannot show what was recorded.
pub(in crate::experiment) fn replay(bytes: &[u8], trusted: &str) -> Result<Replay, Error> {
    if digest(bytes) != trusted {
        return Err(Error::Untrusted);
    }

    let evidence: Evidence = serde_json::from_slice(bytes)?;

    if evidence.version != 1 || evidence.rule != RULE {
        return Err(Error::Rule);
    }

    if evidence.suite.sha256()? != evidence.suite_sha256 {
        return Err(Error::Inconsistent("the controls were changed".into()));
    }

    let controls = evidence.suite.controls()?;
    let mut names = BTreeSet::new();

    // Check the whole record before judging any part of it.
    for program in &evidence.programs {
        if !names.insert(&program.name) {
            return Err(Error::Inconsistent(format!(
                "{} is recorded more than once",
                program.name
            )));
        }

        program.check(&controls)?;
    }

    if names.is_empty() {
        return Err(Error::Inconsistent("no program is recorded".into()));
    }

    let mut findings: Vec<_> = evidence
        .programs
        .iter()
        .map(|program| program.judge(&controls))
        .collect();
    findings.sort_by(|a, b| a.program.cmp(&b.program));

    Ok(Replay {
        plan_sha256: evidence.suite.plan_sha256(),
        suite_sha256: evidence.suite_sha256,
        execution: evidence.execution,
        findings,
        controls,
    })
}
