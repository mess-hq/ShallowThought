//! Freeze the host's question and assignments before dispatch. Neither the
//! producer nor replay supplies a verdict. Both paths check every link first.

use serde::{Deserialize, Serialize};

use super::Error;
use super::compare::{Finding, Judgment};
use super::contract::Format;
use super::index::{Captures, Index, Ledger, Observations, Program, Request, Trial};
use super::io::Delivery;
use super::legacy::{self, Limits};
use super::record::Pins;
use super::suite::{Controls, Suite};
use crate::experiment::{bundle::digest, evaluate::Object, execution::Phase};

// The host bundle and comparison rule evolve independently of the wire version.
const VERSION: u32 = 2;
const RULE: &str = "evaluator-controls-v3";

#[derive(Debug)]
pub(in crate::experiment) struct Evidence {
    manifest: Manifest,
    manifest_sha256: String,
    controls: Controls,
}

impl Evidence {
    pub fn freeze<'a>(
        suite: Suite,
        revision: u64,
        format: Format,
        pins: Pins,
        sources: impl IntoIterator<Item = (&'a str, &'a str)>,
        mut fresh: impl FnMut(Phase) -> String,
    ) -> Result<Self, Error> {
        let controls = suite.for_format(&format)?;
        let mut programs = Vec::new();

        for (name, source) in sources {
            let build = fresh(Phase::Build);
            let mut runs = Vec::new();

            for (id, case) in &controls.cases {
                runs.push(Trial {
                    case: id.clone(),
                    attempt: fresh(Phase::Run),
                    input_sha256: case.input_sha256(),
                    expected_sha256: case.expected_sha256()?,
                });
            }

            programs.push(Program {
                name: name.into(),
                source_sha256: digest(source.as_bytes()),
                build,
                runs,
            });
        }

        let manifest = Manifest {
            rule: RULE.into(),
            revision,
            suite,
            format,
            index: Index { pins, programs },
        };
        let manifest_sha256 = manifest.sha256()?;
        manifest.check(&controls)?;
        Ok(Self {
            manifest,
            manifest_sha256,
            controls,
        })
    }

    /// Every ID this assignment will spend, so that a host can refuse a bad
    /// one before it launches anything.
    pub fn attempts(&self) -> impl Iterator<Item = &str> {
        self.manifest.index.attempts()
    }

    /// The confirmation can show the ordered assignment without disclosing
    /// the withheld records or their answers.
    pub fn assignment(&self) -> (&str, &Index) {
        (&self.manifest.rule, &self.manifest.index)
    }

    /// Even an interrupted assignment must identify the recorded suite.
    pub fn context(&self) -> (u64, &Suite, &Format) {
        (
            self.manifest.revision,
            &self.manifest.suite,
            &self.manifest.format,
        )
    }

    /// Recompute from the frozen inputs even if today's catalog is absent.
    pub fn reply_bytes(&self) -> Option<u64> {
        self.controls.reply_bytes()
    }

    /// Inspect one already verified receipt when a test journal ends before
    /// the bundle. This gives no suite result and fills no missing slot.
    #[cfg(test)]
    pub fn judge_verified(&self, id: &str, activity: &super::Activity) -> Option<Judgment> {
        let case = self.controls.cases.get(id)?;
        Some(Judgment::of(&self.controls.contract, case, activity))
    }

    /// Exercise a different dispatch order before showing an assignment.
    /// The trial IDs and both input and answer digests move together.
    #[cfg(test)]
    pub fn reverse_trials(mut self) -> Result<Self, Error> {
        for program in &mut self.manifest.index.programs {
            program.runs.reverse();
        }

        self.manifest_sha256 = self.manifest.sha256()?;
        Ok(self)
    }

    /// The private runner rehearsal needs the assignment before it has a
    /// bundle. Keep the raw control inputs, including their exact spelling.
    pub fn frozen(&self, pins: &Pins, source: &str) -> Result<String, Error> {
        let index = &self.manifest.index;

        if index.pins != *pins
            || !matches!(&index.programs[..], [p] if p.source_sha256 == digest(source.as_bytes()))
        {
            return Err(Error::Inconsistent("different host or program".into()));
        }

        Ok(serde_json::to_string(&self.manifest)?)
    }

    pub fn from_frozen(text: &str) -> Result<Self, Error> {
        let manifest: Manifest = serde_json::from_str(text)?;
        let controls = manifest.suite.for_format(&manifest.format)?;
        manifest.check(&controls)?;
        let manifest_sha256 = manifest.sha256()?;

        if manifest_sha256 != digest(text.as_bytes()) {
            return Err(Error::Inconsistent("changed frozen manifest".into()));
        }

        Ok(Self {
            manifest,
            manifest_sha256,
            controls,
        })
    }

    /// Explain an already verified trial in an interrupted prefix using
    /// the same checker. This cannot manufacture a complete verdict.
    pub fn retained(&self, bytes: &[u8]) -> Result<Judgment, Error> {
        let index = &self.manifest.index;
        let record = index.pins.admit(bytes)?;
        let trial = index
            .programs
            .iter()
            .flat_map(|p| &p.runs)
            .find(|t| {
                t.attempt == record.attempt && record.input_sha256.as_ref() == Some(&t.input_sha256)
            })
            .ok_or_else(|| Error::Inconsistent("trial absent from the manifest".into()))?;
        let case = &self.controls.cases[&trial.case];
        let activity = super::index::Activity::Recorded(Box::new(record), Box::default());
        Ok(Judgment::of(&self.controls.contract, case, &activity))
    }

    /// The host callback returns one exact record, including on refusal or
    /// uncertain cleanup. Only the current input belongs on the child's stdin.
    pub fn submit<E: From<Error>, T: Into<Delivery>>(
        self,
        ledger: &mut Ledger,
        mut receive: impl FnMut(Request<'_>, Option<&str>) -> Result<T, E>,
    ) -> Result<(Vec<u8>, Replay), E> {
        let (captures, observed) = ledger.capture(&self.manifest.index, |request, case| {
            let input = case.map(|id| self.controls.cases[id].input.as_str());
            receive(request, input).map(Into::into)
        })?;
        let bundle = Bundle {
            version: VERSION,
            manifest: self.manifest,
            manifest_sha256: self.manifest_sha256,
            captures,
        };
        let mut bytes = serde_json::to_vec(&bundle).map_err(Error::from)?;
        bytes.push(b'\n');
        let result = bundle.manifest.judge(self.controls, observed)?;
        Ok((bytes, result))
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    rule: String,
    revision: u64,
    suite: Suite,
    format: Format,
    index: Index,
}

impl Manifest {
    fn sha256(&self) -> Result<String, Error> {
        Ok(digest(&serde_json::to_vec(self)?))
    }

    fn check(&self, controls: &Controls) -> Result<(), Error> {
        if self.rule != RULE || self.revision == 0 {
            return Err(Error::Rule);
        }

        self.index.check()?;

        for program in &self.index.programs {
            if program.runs.len() != controls.len() {
                return Err(Error::Inconsistent("missing control assignment".into()));
            }

            for trial in &program.runs {
                let Some(case) = controls.cases.get(&trial.case) else {
                    return Err(Error::Inconsistent("unknown case assignment".into()));
                };

                if trial.input_sha256 != case.input_sha256()
                    || trial.expected_sha256 != case.expected_sha256()?
                {
                    return Err(Error::Inconsistent("changed case input or answer".into()));
                }
            }
        }

        Ok(())
    }

    fn judge(self, controls: Controls, observations: Observations) -> Result<Replay, Error> {
        let mut findings = Vec::new();

        for program in self.index.programs {
            // check() established a bijection between these slots and cases.
            let runs = &observations[&program.name].runs;
            let judgments = controls
                .cases
                .iter()
                .map(|(id, case)| {
                    let judgment = Judgment::of(&controls.contract, case, &runs[id]);
                    (id.clone(), judgment)
                })
                .collect();
            findings.push(Finding::new(
                &program.name,
                &program.source_sha256,
                &controls.cases,
                judgments,
            ));
        }

        findings.sort_by(|a, b| a.program.cmp(&b.program));
        Ok(Replay {
            suite_sha256: self.suite.sha256()?,
            plan_sha256: self.suite.plan_sha256(),
            rule: self.rule,
            execution: Execution::Linked {
                revision: self.revision,
                pins: Box::new(self.index.pins),
            },
            controls,
            observations,
            findings,
        })
    }
}

#[derive(Deserialize)]
struct Header {
    version: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    version: u32,
    manifest: Manifest,
    manifest_sha256: String,
    captures: Captures,
}

/// Only historical bundles store this tag. For linked records provenance
/// is derived from the host pins after verification of every attempt.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Execution {
    Real {
        toolchain: String,
        recipe_sha256: String,
        limits: Limits,
    },
    Simulated,
    #[serde(skip)]
    Linked {
        revision: u64,
        pins: Box<Pins>,
    },
}

#[derive(Debug)]
pub(in crate::experiment) struct Replay {
    pub suite_sha256: String,
    pub plan_sha256: String,
    pub rule: String,
    pub execution: Execution,
    pub findings: Vec<Finding>,
    pub observations: Observations,
    pub(super) controls: Controls,
}

impl Replay {
    /// The saved qualification has one source and at most one receipt
    /// per attempt. An unstarted case has a judgment but no charge.
    pub fn accounts_for(&self, source: &str, receipts: usize) -> bool {
        let [finding] = self.findings.as_slice() else {
            return false;
        };
        finding.source_sha256 == source
            && finding.judgments.len() == self.controls.cases.len()
            && self.observations.len() == 1
            && self
                .observations
                .get(&finding.program)
                .is_some_and(|program| {
                    program
                        .attempts()
                        .filter(|activity| matches!(activity, super::index::Activity::Recorded(..)))
                        .count()
                        == receipts
                })
    }
}

/// The trusted digest must be kept apart from the evidence.
pub(in crate::experiment) fn replay(bytes: &[u8], trusted: &str) -> Result<Replay, Error> {
    replay_with(bytes, trusted, &mut Ledger::default())
}

pub(in crate::experiment) fn replay_with(
    bytes: &[u8],
    trusted: &str,
    ledger: &mut Ledger,
) -> Result<Replay, Error> {
    if digest(bytes) != trusted {
        return Err(Error::Untrusted);
    }

    let Object(header) = serde_json::from_slice::<Object<Header>>(bytes)?;

    match header.version {
        1 => return legacy::replay(bytes),
        VERSION => {}
        _ => return Err(Error::Rule),
    }

    let bundle: Bundle = serde_json::from_slice(bytes)?;
    let manifest = bundle.manifest;

    if manifest.sha256()? != bundle.manifest_sha256 {
        return Err(Error::Inconsistent("changed frozen manifest".into()));
    }

    let controls = manifest.suite.for_format(&manifest.format)?;
    manifest.check(&controls)?;
    let observed = ledger.reopen(&manifest.index, &bundle.captures)?;
    manifest.judge(controls, observed)
}
