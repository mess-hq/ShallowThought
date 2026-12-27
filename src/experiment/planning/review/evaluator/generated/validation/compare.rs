//! The same calculation gates consent and explains a saved receipt. The
//! only joins to reviewer answers here are to verified, settled records.

use std::collections::BTreeSet;

use super::{Admission, Coverage, Error, History, Issue, Proposed, coverage::CATEGORIES, damaged};
use crate::experiment::controls::{Answer, Answers};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Pending,
    Contradiction,
    Disputed,
    Sparse,
    Hint,
    Clarification,
    Incomplete,
    Corroborated,
}

impl Decision {
    pub(super) fn unresolved(self) -> bool {
        matches!(self, Self::Pending | Self::Incomplete)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    State,
    Quantity,
    Citation,
}

// Field order is the tie-break rule. Handles follow canonical input bytes.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Difference {
    kind: Kind,
    bytes: usize,
    pub handle: String,
    pub check: String,
    pub other: Option<String>,
}

impl Difference {
    pub fn label(&self) -> &'static str {
        match self.kind {
            Kind::State => "state",
            Kind::Quantity => "quantities",
            Kind::Citation => "citations",
        }
    }
}

#[derive(Debug)]
pub struct Assessment {
    pub decision: Decision,
    pub differences: Vec<Difference>,
    pub distinct: usize,
    pub total: usize,
    pub disputed: usize,
    pub coverage: Option<Coverage>,
}

impl Assessment {
    pub fn derive(history: &History<'_>, proposal: &Proposed) -> Result<Self, Error> {
        let mut result = Self {
            decision: Decision::Pending,
            differences: Vec::new(),
            total: proposal.blind.records.len(),
            distinct: 0,
            disputed: 0,
            coverage: None,
        };

        // Compare exact canonical records, never their labels, targets,
        // positions in the private file or just a projection digest.
        let mut earlier: Vec<(Vec<u8>, &str)> = Vec::new();

        for (handle, input) in &proposal.blind.records {
            let key = serde_json::to_vec(input)?;
            let author = proposal.expected(handle)?;
            let mut duplicate = false;

            for (seen, prior) in &earlier {
                if &key == seen {
                    duplicate = true;
                    result.compare(
                        handle,
                        key.len(),
                        author,
                        proposal.expected(prior)?,
                        Some(prior),
                    )?;
                }
            }

            result.distinct += usize::from(!duplicate);
            earlier.push((key, handle.as_str()));
        }

        if !result.differences.is_empty() {
            result.decision = Decision::Contradiction;
            result.differences.sort();
            return Ok(result);
        }

        let Some(record) = history.validation else {
            return Ok(result);
        };

        result.decision = match record.admitted_review() {
            Some(Admission::Answers(answers)) => {
                for (handle, input) in &proposal.blind.records {
                    let author = proposal.expected(handle)?;
                    let review = answers.get(handle).ok_or_else(damaged)?;
                    result.compare(
                        handle,
                        serde_json::to_vec(input)?.len(),
                        author,
                        &review.answers,
                        None,
                    )?;
                }

                result.differences.sort();
                result.disputed = result
                    .differences
                    .iter()
                    .map(|d| &d.handle)
                    .collect::<BTreeSet<_>>()
                    .len();

                let coverage = Coverage::of(&proposal.blind, answers)?;
                let supported = coverage.complete();
                result.coverage = Some(coverage);

                if result.disputed != 0 {
                    Decision::Disputed
                } else if !supported {
                    Decision::Sparse
                } else {
                    Decision::Corroborated
                }
            }
            Some(Admission::Issue {
                kind: Issue::Clarification,
                ..
            }) => Decision::Clarification,
            Some(Admission::Issue {
                kind: Issue::Hint, ..
            }) => Decision::Hint,
            _ => Decision::Incomplete,
        };
        Ok(result)
    }

    /// Each canonical input can support at most one category. This limits
    /// new work without replacing a contradiction or a recorded verdict.
    pub fn unmet_input_minimum(&self) -> Option<usize> {
        let minimum = CATEGORIES.len();
        (self.decision.unresolved() && self.distinct < minimum).then_some(minimum)
    }

    pub fn can_request(&self) -> bool {
        self.decision.unresolved() && self.unmet_input_minimum().is_none()
    }

    fn compare(
        &mut self,
        handle: &str,
        bytes: usize,
        left: &Answers,
        right: &Answers,
        other: Option<&str>,
    ) -> Result<(), Error> {
        for (name, author) in left {
            let reviewer = right.get(name).ok_or_else(damaged)?;

            for kind in differences(author, reviewer) {
                self.differences.push(Difference {
                    kind,
                    bytes,
                    handle: handle.into(),
                    check: name.clone(),
                    other: other.map(str::to_owned),
                });
            }
        }

        Ok(())
    }
}

impl Proposed {
    pub fn expected(&self, handle: &str) -> Result<&Answers, Error> {
        let id = self.private.mapping.get(handle).ok_or_else(damaged)?;
        self.answers.get(id).ok_or_else(damaged)
    }
}

impl super::Record {
    pub fn admitted_review(&self) -> Option<&Admission> {
        if !self.counted() || self.stop.is_some() || self.retired.is_some() {
            return None;
        }

        self.products.as_ref()?.review.as_ref()
    }
}

// Retain all three differences on one check, even when the state alone
// would suffice to hold the entire proposal.
fn differences(left: &Answer, right: &Answer) -> impl Iterator<Item = Kind> {
    [
        (left.state != right.state).then_some(Kind::State),
        (left.quantities != right.quantities).then_some(Kind::Quantity),
        (left.observations != right.observations).then_some(Kind::Citation),
    ]
    .into_iter()
    .flatten()
}
