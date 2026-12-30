//! Judge an evaluator by controls that were fixed without it.
//!
//! The controls hold small records and the checks each one calls for. An
//! evaluator sees one record at a time. This module compares its complete
//! recorded responses with the answers and names the example that settles it.
//!
//! It starts no process, calls no provider and knows nothing about what a
//! domain measures. A result covers the listed controls only. It changes no
//! plan, review or approval.

mod compare;
mod contract;
mod evidence;
mod index;
mod io;
mod legacy;
mod record;
#[cfg(test)]
mod report;
mod suite;

pub(super) use compare::{Judgment, Kind};
pub(super) use contract::{
    Answer, Answers, Derived, Format, State, admit_answers, declaration_summary,
};
pub(super) use evidence::{Evidence, Execution, Replay, replay};
pub(super) use index::{Index, Ledger, Request};
pub(super) use record::Pins;

pub(super) use suite::Suite;
#[cfg(test)]
pub(super) use {
    compare::{Finding, Outcome},
    contract::stdout_floor,
    evidence::replay_with,
    index::{Activity, Captures, Program, Trial},
    io::{Delivery, IoCause, IoFailure, Notes},
    legacy::{Capture, Exit, Stream},
    report::render,
};

#[cfg(test)]
pub(super) use legacy::historical_fixture;
#[cfg(test)]
pub(super) use tests::sizing::widest_reply;

/// Decode the public evaluator protocol without consulting synthetic answers.
pub(super) fn quantities(
    declaration: &str,
    bytes: &[u8],
    ids: &std::collections::BTreeSet<String>,
) -> Result<Answers, String> {
    contract::Contract::read(declaration, &Format::QuantitiesV1)?.parse(bytes, ids, &Answers::new())
}

#[cfg(test)]
mod tests;

/// Why no conclusion can be drawn. None of these says that a program is wrong.
#[derive(Debug, thiserror::Error)]
pub(super) enum Error {
    #[error("the evidence does not match the trusted SHA-256")]
    Untrusted,
    #[error("this build cannot apply the comparison rule in the evidence")]
    Rule,
    #[error("invalid controls. {0}")]
    Controls(String),
    #[error("inconsistent evidence. {0}")]
    Inconsistent(String),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
}
