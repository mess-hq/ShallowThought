//! Decide what one response shows, then which case settles the whole suite.
//! Wrong behaviour, an unreadable response and an unfinished run stay apart.

use std::collections::BTreeMap;
use std::fmt;

use super::contract::{Answer, Contract};
use super::index::Activity;
use super::legacy::{Capture, Exit};
use super::suite::Case;

/// How an admitted answer differs. The first listed says the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::experiment) enum Kind {
    State,
    Quantity,
    /// The right state for reasons that leave out or add an observation.
    Citation,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) struct Difference {
    pub kind: Kind,
    pub check: String,
    pub expected: Answer,
    pub observed: Answer,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Judgment {
    Matched,
    /// A readable response that says something else. The decisive one is first.
    Mismatch(Vec<Difference>),
    /// The program broke the output contract. Its behaviour stays unknown.
    Rejected(String),
    /// The attempt did not yield a clean execution.
    Incomplete(String),
    /// The host withheld dispatch. There are no process bytes for this case.
    Unstarted(String),
}

impl Judgment {
    pub(super) fn of(contract: &Contract, case: &Case, activity: &Activity) -> Self {
        match activity {
            Activity::Recorded(record, _) if record.clean() => {
                Self::compare(contract, case, &record.stdout)
            }
            Activity::Recorded(..) => Self::Incomplete(activity.reason()),
            Activity::Unstarted(why) => Self::Unstarted(why.clone()),
        }
    }

    pub(super) fn historical(contract: &Contract, case: &Case, capture: &Capture) -> Self {
        if capture.exit != Exit::Code(0) {
            return Self::Incomplete(capture.exit.to_string());
        }

        match capture.stdout.bytes() {
            Some(bytes) => Self::compare(contract, case, bytes),
            None => Self::Rejected("the output is not text".into()),
        }
    }

    fn compare(contract: &Contract, case: &Case, stdout: &[u8]) -> Self {
        let answers = match contract.parse(stdout, &case.record, &case.expected) {
            Ok(answers) => answers,
            Err(problem) => return Self::Rejected(problem),
        };

        let mut differences: Vec<_> = case
            .expected
            .iter()
            .filter_map(|(check, expected)| {
                let observed = answers.get(check)?;
                Some(Difference {
                    kind: kind(expected, observed)?,
                    check: check.clone(),
                    expected: expected.clone(),
                    observed: observed.clone(),
                })
            })
            .collect();

        if differences.is_empty() {
            return Self::Matched;
        }

        differences.sort_by_key(|d| (d.kind, d.check != case.target, d.check.clone()));
        Self::Mismatch(differences)
    }

    /// A complete answer can fail the format or the comparison. Missing
    /// bytes alone cannot show that either requirement was violated.
    pub fn failed(&self) -> bool {
        matches!(self, Self::Mismatch(_) | Self::Rejected(_))
    }

    // Lower settles more. A match settles nothing on its own.
    fn rank(&self) -> Option<usize> {
        match self {
            Self::Matched => None,
            Self::Mismatch(differences) => differences.first().map(|d| d.kind as usize),
            Self::Rejected(_) => Some(3),
            Self::Incomplete(_) => Some(4),
            Self::Unstarted(_) => Some(5),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Outcome {
    Failed,
    Incomplete,
    Passed,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Failed => "FAILED A CONTROL",
            Self::Incomplete => "INCOMPLETE",
            Self::Passed => "PASSED THE LISTED CONTROLS",
        })
    }
}

/// What the whole suite says about one program.
#[derive(Debug)]
pub(in crate::experiment) struct Finding {
    pub program: String,
    pub source_sha256: String,
    pub judgments: BTreeMap<String, Judgment>,
    /// The case to read first. Absent only after a pass.
    pub decisive: Option<String>,
}

impl Finding {
    pub(super) fn new(
        program: &str,
        source_sha256: &str,
        cases: &BTreeMap<String, Case>,
        judgments: BTreeMap<String, Judgment>,
    ) -> Self {
        // The clearest failure on the smallest record, whatever ran first.
        let decisive = judgments
            .iter()
            .filter_map(|(id, judgment)| {
                Some((judgment.rank()?, cases.get(id)?.record.len(), id.clone()))
            })
            .min()
            .map(|(_, _, id)| id);

        Self {
            program: program.into(),
            source_sha256: source_sha256.into(),
            judgments,
            decisive,
        }
    }

    /// A later timeout never hides a confirmed failure.
    pub fn outcome(&self) -> Outcome {
        let any = |test: fn(&Judgment) -> bool| self.judgments.values().any(test);

        if any(Judgment::failed) {
            Outcome::Failed
        } else if any(|j| matches!(j, Judgment::Incomplete(_) | Judgment::Unstarted(_))) {
            Outcome::Incomplete
        } else {
            Outcome::Passed
        }
    }
}

fn kind(expected: &Answer, observed: &Answer) -> Option<Kind> {
    if expected.state != observed.state {
        Some(Kind::State)
    } else if expected.quantities != observed.quantities {
        Some(Kind::Quantity)
    } else if expected.observations != observed.observations {
        Some(Kind::Citation)
    } else {
        None
    }
}
