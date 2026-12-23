//! The same decision rules consume live output and saved output. Neither
//! submission metadata nor file names are inputs to these rules.

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

use super::process::{Capture, Status};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Contract {
    pub version: u32,
    pub baseline: String,
    pub evaluator: String,
    pub cases: Vec<Case>,
    pub workload: serde_json::Value,
}

impl Contract {
    pub fn validate(&self) -> Result<(), super::Error> {
        let mut names = BTreeSet::new();

        if self.version != 1
            || self.cases.is_empty()
            || self
                .cases
                .iter()
                .any(|case| case.name.trim().is_empty() || !names.insert(&case.name))
            || self.workload.is_null()
        {
            return Err(super::Error::Invalid(
                "expected contract v1 with unique named cases and a workload".into(),
            ));
        }

        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Case {
    pub name: String,
    pub input: Sample,
    pub expected: Sample,
}

// A missing field is a protocol error. An explicit null is a valid sample.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub(super) enum Sample {
    List(Vec<i64>),
    Null,
}

impl fmt::Display for Sample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::List(values) => write!(f, "{values:?}"),
            Self::Null => f.write_str("null"),
        }
    }
}

// Derived structs also accept positional sequences. Require a map at the
// evaluator boundary, then let the derive see every key, including duplicates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(super) struct Object<T>(pub T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NamedFields<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for NamedFields<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object with named fields")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(NamedFields(std::marker::PhantomData))
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    pub name: String,
    pub actual: Sample,
    pub after: Sample,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Timing {
    nanoseconds: u64,
}

// Which frozen implementation a step runs. The version check runs neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Baseline,
    Candidate,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Step {
    Version,
    Baseline,
    Candidate,
    BaselineTime,
    CandidateTime,
    FollowUpBaseline,
    FollowUpCandidate,
    ChallengeBaseline,
    ChallengeCandidate,
    ReopenBaseline,
    ReopenCandidate,
}

impl Step {
    pub const ORDER: [Self; 5] = [
        Self::Version,
        Self::Baseline,
        Self::Candidate,
        Self::BaselineTime,
        Self::CandidateTime,
    ];

    pub const INVESTIGATION: [Self; 5] = [
        Self::Version,
        Self::Baseline,
        Self::Candidate,
        Self::FollowUpBaseline,
        Self::FollowUpCandidate,
    ];

    pub const CHALLENGE: [Self; 9] = [
        Self::Version,
        Self::Baseline,
        Self::Candidate,
        Self::FollowUpBaseline,
        Self::FollowUpCandidate,
        Self::ChallengeBaseline,
        Self::ChallengeCandidate,
        Self::ReopenBaseline,
        Self::ReopenCandidate,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Version => "version",
            Self::Baseline => "baseline",
            Self::Candidate => "candidate",
            Self::BaselineTime => "baseline-time",
            Self::CandidateTime => "candidate-time",
            Self::FollowUpBaseline => "follow-up-baseline",
            Self::FollowUpCandidate => "follow-up-candidate",
            Self::ChallengeBaseline => "challenge-baseline",
            Self::ChallengeCandidate => "challenge-candidate",
            Self::ReopenBaseline => "reopen-baseline",
            Self::ReopenCandidate => "reopen-candidate",
        }
    }

    pub fn command(self) -> [&'static str; 3] {
        let action = match self {
            Self::Version => "version",
            Self::Baseline
            | Self::Candidate
            | Self::FollowUpBaseline
            | Self::FollowUpCandidate
            | Self::ChallengeBaseline
            | Self::ChallengeCandidate
            | Self::ReopenBaseline
            | Self::ReopenCandidate => "check",
            Self::BaselineTime | Self::CandidateTime => "time",
        };
        ["/bin/sh", "./evaluate.sh", action]
    }

    // Exhaustive on purpose. A new step cannot run until its role is named,
    // so it can never fall back to the reference in the candidate's place.
    pub fn role(self) -> Option<Role> {
        match self {
            Self::Version => None,
            Self::Baseline
            | Self::BaselineTime
            | Self::FollowUpBaseline
            | Self::ChallengeBaseline
            | Self::ReopenBaseline => Some(Role::Baseline),
            Self::Candidate
            | Self::CandidateTime
            | Self::FollowUpCandidate
            | Self::ChallengeCandidate
            | Self::ReopenCandidate => Some(Role::Candidate),
        }
    }

    // The position of this step's pair among the investigation probes.
    // Timing and the version check belong to none of them.
    pub fn round(self) -> Option<usize> {
        Evaluation::PROBES.iter().position(|mode| {
            let (baseline, candidate) = mode.checks();
            self == baseline || self == candidate
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Evaluation {
    Timed,
    Correctness,
    FollowUp,
    Challenge,
    Reopen,
}

impl Evaluation {
    pub const PROBES: [Self; 4] = [
        Self::Correctness,
        Self::FollowUp,
        Self::Challenge,
        Self::Reopen,
    ];

    pub fn checks(self) -> (Step, Step) {
        match self {
            Self::Timed | Self::Correctness => (Step::Baseline, Step::Candidate),
            Self::FollowUp => (Step::FollowUpBaseline, Step::FollowUpCandidate),
            Self::Challenge => (Step::ChallengeBaseline, Step::ChallengeCandidate),
            Self::Reopen => (Step::ReopenBaseline, Step::ReopenCandidate),
        }
    }
}

#[derive(Debug, Error)]
pub(super) enum Failure {
    #[error("{step} failed ({status}){diagnostic}")]
    Tool {
        step: &'static str,
        status: Status,
        diagnostic: String,
    },
    #[error("malformed {0} output: {1}")]
    Malformed(&'static str, String),
    #[error("invalid baseline\n{0}")]
    Baseline(String),
    #[error("missing or unexpected observation for {0}")]
    Missing(&'static str),
    #[error("research stopped ({0})")]
    Research(String),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Verdict {
    Passed,
    Rejected,
    Unresolved,
}

#[derive(Debug)]
pub(super) struct Assessment {
    pub tool: String,
    pub observations: Vec<Observation>,
    pub counterexample: Option<String>,
    pub timings: Option<(u64, u64)>,
}

impl Assessment {
    pub fn difference(&self, other: &Self) -> Option<String> {
        // Both baselines must have matched every expectation to get here.
        let (old, new) = self
            .observations
            .iter()
            .zip(&other.observations)
            .find(|(old, new)| old != new)?;
        Some(format!(
            "case      {}\nrecorded  {} (input after {})\nfresh     {} (input after {})",
            old.name, old.actual, old.after, new.actual, new.after
        ))
    }

    pub fn verdict(&self) -> Verdict {
        if self.counterexample.is_some() {
            Verdict::Rejected
        } else {
            Verdict::Passed
        }
    }

    pub fn describe(&self) -> String {
        if let Some(example) = &self.counterexample {
            return format!("REJECTED\n{example}\ntiming    skipped");
        }

        let mut summary = format!("PASSED — {} correctness cases", self.observations.len());

        if let Some((baseline, candidate)) = self.timings {
            summary.push_str(&format!(
                "\nbaseline  {baseline} ns\ncandidate {candidate} ns\nOne fixed workload, descriptive timings only."
            ));
        }

        summary
    }
}

fn check(step: Step, cases: &[Case], bytes: &[u8]) -> Result<Vec<Observation>, Failure> {
    let rows: Vec<Object<Observation>> = serde_json::from_slice(bytes)
        .map_err(|e| Failure::Malformed(step.name(), e.to_string()))?;

    // Validate the entire response before accepting even the first mismatch.
    if rows.len() != cases.len()
        || rows
            .iter()
            .zip(cases)
            .any(|(Object(row), case)| row.name != case.name)
    {
        return Err(Failure::Malformed(
            step.name(),
            "expected one result per case in contract order".into(),
        ));
    }

    Ok(rows.into_iter().map(|Object(row)| row).collect())
}

fn first_failure(cases: &[Case], rows: &[Observation]) -> Option<String> {
    for (case, row) in cases.iter().zip(rows) {
        let mutated = row.after != case.input;
        if row.actual != case.expected || mutated {
            let mut detail = format!(
                "case      {}\ninput     {}\nexpected  {}\nactual    {}",
                case.name, case.input, case.expected, row.actual
            );

            if mutated {
                detail.push_str(&format!("\ninput mutated to {}", row.after));
            }

            return Some(detail);
        }
    }

    None
}

pub(super) fn assess(
    contract: &Contract,
    mode: Evaluation,
    mut observe: impl FnMut(Step) -> Option<Capture>,
) -> Result<Assessment, Failure> {
    let mut output = |step: Step| {
        let capture = observe(step).ok_or(Failure::Missing(step.name()))?;

        if capture.status != Status::Exit(0) {
            let diagnostic = String::from_utf8_lossy(&capture.stderr);
            return Err(Failure::Tool {
                step: step.name(),
                status: capture.status,
                diagnostic: if diagnostic.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\n{}",
                        diagnostic.trim().chars().take(1024).collect::<String>()
                    )
                },
            });
        }

        Ok(capture.stdout)
    };
    let version = output(Step::Version)?;
    let tool = std::str::from_utf8(&version)
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('\n'))
        .ok_or_else(|| Failure::Malformed("version", "expected one tool version line".into()))?;
    let cases = &contract.cases;
    let (reference, candidate) = mode.checks();
    let baseline = check(reference, cases, &output(reference)?)?;

    if let Some(detail) = first_failure(cases, &baseline) {
        return Err(Failure::Baseline(detail));
    }

    let observations = check(candidate, cases, &output(candidate)?)?;
    let counterexample = first_failure(cases, &observations);

    let timings = if mode == Evaluation::Timed && counterexample.is_none() {
        let mut time = |step: Step| {
            serde_json::from_slice::<Object<Timing>>(&output(step)?)
                .map(|Object(t)| t.nanoseconds)
                .map_err(|e| Failure::Malformed(step.name(), e.to_string()))
        };
        Some((time(Step::BaselineTime)?, time(Step::CandidateTime)?))
    } else {
        None
    };
    Ok(Assessment {
        tool: tool.to_owned(),
        observations,
        counterexample,
        timings,
    })
}

#[cfg(test)]
mod tests {
    use super::{Evaluation, Role, Step};

    #[test]
    fn each_probe_step_takes_its_role_and_round_from_its_pair() {
        for (round, mode) in Evaluation::PROBES.into_iter().enumerate() {
            let (baseline, candidate) = mode.checks();
            assert_eq!(baseline.role(), Some(Role::Baseline));
            assert_eq!(candidate.role(), Some(Role::Candidate));
            assert_eq!(baseline.round(), Some(round));
            assert_eq!(candidate.round(), Some(round));
        }

        // Every step a challenge can run is covered by one of those pairs.
        for step in Step::CHALLENGE.into_iter().skip(1) {
            assert!(step.role().is_some() && step.round().is_some());
        }

        assert_eq!((Step::Version.role(), Step::Version.round()), (None, None));
        assert_eq!(Step::BaselineTime.role(), Some(Role::Baseline));
        assert_eq!(Step::CandidateTime.role(), Some(Role::Candidate));
        assert_eq!(Step::BaselineTime.round(), None);
        assert_eq!(Step::CandidateTime.round(), None);
    }
}
