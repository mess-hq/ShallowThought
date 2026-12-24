//! Which execution records this host accepts. A record describes one attempt
//! and never supplies its own trust policy.

use serde::{Deserialize, Serialize};

use super::Error;
use crate::experiment::execution::{
    Cleanup, Invalid, Limits, Mode, Phase, Record, Status, literal,
};

/// Selected by the host before the first dispatch, including on refusal.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Pins {
    #[serde(deserialize_with = "literal")]
    pub mode: Mode,
    pub runner: String,
    pub toolchain: String,
    pub policy: String,
    pub build: Limits,
    pub run: Limits,
}

impl Pins {
    pub(super) fn check(&self) -> Result<(), Error> {
        if self.runner.is_empty() || self.toolchain.is_empty() || self.policy.is_empty() {
            return Err(Error::Controls("missing execution identity".into()));
        }

        Ok(())
    }

    /// Decode the producer's bytes directly and hold them to this selection.
    pub(super) fn admit(&self, bytes: &[u8]) -> Result<Record, Error> {
        let record = Record::decode(bytes)?;

        if record.mode != self.mode
            || record.runner != self.runner
            || record.toolchain != self.toolchain
            || record.policy != self.policy
        {
            return Err(Error::Inconsistent("mixed execution provenance".into()));
        }

        let limits = match record.phase {
            Phase::Build => self.build,
            Phase::Run => self.run,
        };

        if record.limits != limits {
            return Err(Error::Inconsistent("wrong phase limits".into()));
        }

        Ok(record)
    }
}

impl From<Invalid> for Error {
    fn from(invalid: Invalid) -> Self {
        match invalid {
            Invalid::Data(error) => Self::Data(error),
            other => Self::Inconsistent(other.to_string()),
        }
    }
}

/// How an attempt ended, in the contract's own words.
pub(super) fn reason(record: &Record) -> String {
    let status = match record.status {
        Status::Exit => "exit",
        Status::Signal => "signal",
        Status::Timeout => "timeout",
        Status::ResourceLimit => "resource_limit",
        Status::OutputLimit => "output_limit",
        Status::Cancelled => "cancelled",
        Status::Unavailable => "unavailable",
        Status::IoError => "io_error",
        Status::Uncertain => "uncertain",
    };

    let code = record.code.map(|n| format!(" {n}")).unwrap_or_default();

    let cleanup = match record.cleanup {
        Cleanup::Confirmed => "confirmed",
        Cleanup::NotStarted => "not_started",
        Cleanup::Unknown => "unknown",
    };

    let cut = if record.truncated {
        " · truncated"
    } else {
        ""
    };

    format!("{status}{code} · cleanup {cleanup}{cut}")
}
