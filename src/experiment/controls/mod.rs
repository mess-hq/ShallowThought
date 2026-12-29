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
mod report;
mod suite;

pub(super) use compare::{Finding, Judgment, Kind, Outcome};
pub(super) use contract::{
    Answer, Answers, Derived, Format, State, admit_answers, declaration_summary, stdout_floor,
};
pub(super) use evidence::{Evidence, Execution, Replay, replay, replay_with};
pub(super) use index::{Activity, Captures, Index, Ledger, Program, Request, Trial};
pub(super) use io::{Delivery, IoCause, IoFailure, Notes};
pub(super) use legacy::{Capture, Exit, Stream};
pub(super) use record::Pins;
pub(super) use report::render;
pub(super) use suite::Suite;

#[cfg(test)]
pub(super) use legacy::historical_fixture;
#[cfg(test)]
pub(super) use tests::sizing::widest_reply;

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
