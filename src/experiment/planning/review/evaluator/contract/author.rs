//! The strict evaluator reply stays the same for all three request versions.
//! Source is inert text. A cited line establishes only where to look.

use serde::{Deserialize, Serialize};

use super::{MAX_REPLY, Object, Request};
use crate::experiment::{
    escape::diagnostic,
    planning::{contract::prose as brief_prose, review::contract::prose},
    worker::reviewable,
};

const MAX_INPUTS: usize = 32;
const MAX_COVERAGE: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u32,
    answer: Object<Reply>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in super::super) enum Reply {
    Evaluator(Box<Draft>),
    Inability { reason: String, missing: String },
}

/// The author's words and program. No field can report a result.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Draft {
    pub source: String,
    pub checks: String,
    pub can_answer: String,
    pub inputs: Vec<Object<Input>>,
    pub missing_data: String,
    pub coverage: Vec<Object<Coverage>>,
}

impl Draft {
    fn check(&self, references: &[String]) -> Result<(), Refusal> {
        if self.source.trim().is_empty() || !reviewable(&self.source) {
            return Err(unreadable("source"));
        }

        if ![&self.checks, &self.can_answer, &self.missing_data]
            .into_iter()
            .all(|text| prose(text))
        {
            return Err(unreadable("description"));
        }

        let inputs = &self.inputs;

        if !(1..=MAX_INPUTS).contains(&inputs.len())
            || !inputs.iter().enumerate().all(|(i, Object(input))| {
                input.readable() && !inputs[..i].iter().any(|x| x.0.name == input.name)
            })
        {
            return Err(unreadable("list of inputs"));
        }

        if self.coverage.len() > MAX_COVERAGE {
            return Err(unreadable("list of plan references"));
        }

        self.check_coverage(references)
    }

    fn check_coverage(&self, references: &[String]) -> Result<(), Refusal> {
        let lines = self.lines();

        for Object(entry) in &self.coverage {
            let path = diagnostic(&entry.plan, 128);

            if !references.contains(&entry.plan) {
                return Err(Refusal::new(
                    Validation::UnknownReference,
                    &format!("{path} is not an approved text to account for"),
                ));
            }

            match &entry.by.0 {
                By::Source { first, last } if (1..=*last).contains(first) && *last <= lines => {}
                By::Source { first, last } => {
                    return Err(Refusal::new(
                        Validation::InvalidLines,
                        &format!("{path} names lines {first}–{last} of a {lines}-line source"),
                    ));
                }
                By::Owner { duty } if prose(duty) => {}
                By::Owner { .. } => return Err(unreadable("duty of the experiment owner")),
            }
        }

        match references
            .iter()
            .find(|path| !self.coverage.iter().any(|entry| &entry.0.plan == *path))
        {
            Some(path) => Err(Refusal::new(
                Validation::MissingReference,
                &format!("nothing accounts for {path}"),
            )),
            None => Ok(()),
        }
    }

    pub fn lines(&self) -> usize {
        self.source.split_inclusive('\n').count()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Input {
    pub name: String,
    pub unit: String,
    pub description: String,
}

impl Input {
    fn readable(&self) -> bool {
        [&self.name, &self.unit, &self.description]
            .into_iter()
            .all(|text| brief_prose(text))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Coverage {
    pub plan: String,
    pub by: Object<By>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(in super::super) enum By {
    Source { first: usize, last: usize },
    Owner { duty: String },
}

/// What the engine established about the reply. None of these says that an
/// evaluator behaves as described.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in super::super) enum Validation {
    Contract,
    Controls,
    Reviewed,
    Clarification,
    Hint,
    Evaluator,
    Inability,
    InvalidReply,
    UnknownReference,
    MissingReference,
    InvalidLines,
    Oversized,
    Failed,
}

impl Validation {
    pub fn of(checked: &Result<Reply, Refusal>) -> Self {
        match checked {
            Ok(Reply::Evaluator(_)) => Self::Evaluator,
            Ok(Reply::Inability { .. }) => Self::Inability,
            Err(refusal) => refusal.kind,
        }
    }
}

#[derive(Debug)]
pub(in super::super) struct Refusal {
    pub(in super::super) kind: Validation,
    pub reason: String,
}

impl Refusal {
    pub(in super::super) fn new(kind: Validation, reason: &str) -> Self {
        Self {
            kind,
            reason: reason.into(),
        }
    }
}

fn unreadable(part: &str) -> Refusal {
    Refusal::new(
        Validation::InvalidReply,
        &format!("the {part} is empty, repeated, too long or holds hidden characters"),
    )
}

impl Request {
    pub fn validate(&self, text: &str) -> Result<Reply, Refusal> {
        if text.len() > MAX_REPLY {
            return Err(Refusal::new(
                Validation::Oversized,
                "the reply exceeds 32 KiB",
            ));
        }

        let Ok(Object(Response {
            version: 1,
            answer: Object(reply),
        })) = serde_json::from_str(text)
        else {
            return Err(Refusal::new(
                Validation::InvalidReply,
                "the reply does not match the version 1 schema",
            ));
        };

        match &reply {
            Reply::Evaluator(draft) => draft.check(&self.authoring()?.references)?,
            Reply::Inability { reason, missing } if prose(reason) && prose(missing) => {}
            Reply::Inability { .. } => return Err(unreadable("reason or missing fact")),
        }

        Ok(reply)
    }
}
