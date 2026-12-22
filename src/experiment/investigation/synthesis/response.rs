//! The engine checks relationships, not the truth of natural language.
//! The worker cannot return a verdict, probe choice or executable action.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{MAX_ANSWER, MAX_CHECK, MAX_CITATIONS, MAX_REPLY, MAX_UNCERTAINTY, Request};
use crate::experiment::{escape::printable, worker};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Error)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Invalid {
    #[error("reply exceeds the byte limit")]
    Oversized,
    #[error("malformed synthesis reply")]
    Malformed,
    #[error("wrong request or response version")]
    Parent,
    #[error("invalid answer, abstention or suggestion")]
    Text,
    #[error("incorrect or missing evidence citation")]
    Citation,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Response {
    version: u32,
    parent: String,
    pub abstention: String,
    pub answer: String,
    pub citations: Vec<String>,
    pub suggestion: Option<Suggestion>,
}

impl Response {
    pub(super) fn read(message: &str, request: &Request) -> Result<Self, Invalid> {
        if message.len() > MAX_REPLY {
            return Err(Invalid::Oversized);
        }

        // Typed decoding rejects duplicate keys. Comparing the JSON shape
        // also rejects positional structs and missing nullable fields.
        let reply: Self = serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;
        let input: serde_json::Value =
            serde_json::from_str(message).map_err(|_| Invalid::Malformed)?;

        if serde_json::to_value(&reply).map_err(|_| Invalid::Malformed)? != input {
            return Err(Invalid::Malformed);
        }

        if reply.version != super::WIRE_VERSION || reply.parent != request.parent {
            return Err(Invalid::Parent);
        }

        if reply.abstention.is_empty() {
            reply.check_answer(request)?;
        } else if !prose(&reply.abstention, MAX_ANSWER)
            || !reply.answer.is_empty()
            || !reply.citations.is_empty()
            || reply.suggestion.is_some()
        {
            return Err(Invalid::Text);
        }

        Ok(reply)
    }

    fn check_answer(&self, request: &Request) -> Result<(), Invalid> {
        if !prose(&self.answer, MAX_ANSWER) {
            return Err(Invalid::Text);
        }

        citations(request, &self.citations)?;

        if !request
            .required
            .iter()
            .all(|fact| self.citations.contains(fact))
            || !request.observations.last().is_some_and(|row| {
                row.tests
                    .iter()
                    .any(|test| self.citations.contains(&test.fact))
            })
        {
            return Err(Invalid::Citation);
        }

        let Some(suggestion) = &self.suggestion else {
            return Ok(());
        };

        if !prose(&suggestion.check, MAX_CHECK) || !prose(&suggestion.uncertainty, MAX_UNCERTAINTY)
        {
            return Err(Invalid::Text);
        }

        citations(request, &suggestion.citations)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Suggestion {
    pub check: String,
    pub uncertainty: String,
    pub citations: Vec<String>,
}

fn citations(request: &Request, facts: &[String]) -> Result<(), Invalid> {
    let mut seen = BTreeSet::new();

    if !(1..=MAX_CITATIONS).contains(&facts.len())
        || facts
            .iter()
            .any(|id| !seen.insert(id) || request.probe(id).is_none())
    {
        return Err(Invalid::Citation);
    }

    Ok(())
}

// Only the renderer supplies bracketed references and line breaks.
fn prose(text: &str, limit: usize) -> bool {
    !text.trim().is_empty()
        && text.len() <= limit
        && !text.contains(['[', ']'])
        && worker::reviewable(text)
        && text.chars().all(printable)
}
