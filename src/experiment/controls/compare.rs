//! Decide what one response shows, then which case settles the whole suite.
//! Wrong behaviour, an unreadable response and an unfinished run stay apart.

use std::collections::BTreeMap;
use std::fmt;

use super::contract::{Answer, Contract};
use super::evidence::{Capture, Exit};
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
    /// The program did not finish, so this control settles nothing.
    Incomplete(String),
}

impl Judgment {
    pub(super) fn of(contract: &Contract, case: &Case, capture: &Capture) -> Self {
        match capture.exit {
            Exit::Code(0) => {}
            Exit::Code(status) => {
                return Self::Rejected(format!("the program exited with status {status}"));
            }
            _ => return Self::Incomplete(capture.exit.to_string()),
        }

        let answers = match capture
            .stdout
            .bytes()
            .ok_or_else(|| "the output is not text".to_owned())
            .and_then(|bytes| contract.parse(bytes, &case.record))
        {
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

    // Lower settles more. A match settles nothing on its own.
    fn rank(&self) -> Option<usize> {
        match self {
            Self::Matched => None,
            Self::Mismatch(differences) => differences.first().map(|d| d.kind as usize),
            Self::Rejected(_) => Some(3),
            Self::Incomplete(_) => Some(4),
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

        if any(|j| matches!(j, Judgment::Mismatch(_) | Judgment::Rejected(_))) {
            Outcome::Failed
        } else if any(|j| matches!(j, Judgment::Incomplete(_))) {
            Outcome::Incomplete
        } else {
            Outcome::Passed
        }
    }
}
