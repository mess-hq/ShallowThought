//! Record the terminal investigation before admitting any optional work.
//! A ready checkpoint is recoverable. Only settled states can be published.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{Attempt, Error, Request, Terminal};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Error)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Skip {
    #[error("first check matched")]
    FirstMatch,
    #[error("input changed")]
    Mutation,
    #[error("research worker abstained")]
    ResearchAbstained,
    #[error("research incomplete")]
    Incomplete,
    #[error("result unresolved")]
    Unresolved,
    #[error("no usable prediction test")]
    NoTest,
    #[error("request exceeds the byte limit")]
    RequestLimit,
    #[error("local-only resume")]
    LocalOnly,
    #[error("cancelled before launch")]
    Cancelled,
    #[error("no time remaining")]
    Expired,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum State {
    Ready,
    Skipped { reason: Skip, at_unix_ms: u64 },
    Attempt(Box<Attempt>),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Checkpoint {
    history_sha256: String,
    recorded_unix_ms: u64,
    state: State,
}

impl Checkpoint {
    pub fn new(terminal: Terminal, now: u64) -> Self {
        let state = match terminal.request {
            Ok(_) => State::Ready,
            Err(reason) => State::Skipped {
                reason,
                at_unix_ms: now,
            },
        };

        Self {
            history_sha256: terminal.history_sha256,
            recorded_unix_ms: now,
            state,
        }
    }

    pub fn ready(&self) -> bool {
        matches!(self.state, State::Ready)
    }

    pub fn settled(&self) -> bool {
        !self.ready() && self.attempt().is_none_or(|a| a.completion.is_some())
    }

    pub fn attempt(&self) -> Option<&Attempt> {
        match &self.state {
            State::Attempt(attempt) => Some(attempt),
            _ => None,
        }
    }

    pub fn pending_mut(&mut self) -> Option<&mut Attempt> {
        match &mut self.state {
            State::Attempt(a) if a.completion.is_none() => Some(a),
            _ => None,
        }
    }

    pub fn skip(&mut self, reason: Skip, now: u64) -> Result<(), Error> {
        if !self.ready() {
            return Err(invalid());
        }

        self.state = State::Skipped {
            reason,
            at_unix_ms: now,
        };
        Ok(())
    }

    pub fn begin(
        &mut self,
        terminal: Terminal,
        id: String,
        owner: &str,
        now: u64,
    ) -> Result<(Attempt, Request), Error> {
        if !self.ready() || self.history_sha256 != terminal.history_sha256 {
            return Err(invalid());
        }

        let attempt = Attempt::new(&terminal, self.recorded_unix_ms, id, owner, now)?;
        self.state = State::Attempt(Box::new(attempt.clone()));
        Ok((attempt, terminal.request.map_err(|_| invalid())?))
    }

    pub fn verify(&self, terminal: &Terminal, published: bool) -> Result<(), Error> {
        if terminal.history_sha256 != self.history_sha256
            || self.recorded_unix_ms < terminal.earliest
            || (published && !self.settled())
        {
            return Err(invalid());
        }

        match (&self.state, &terminal.request) {
            (State::Ready, Ok(_)) => Ok(()),
            (State::Attempt(attempt), Ok(_)) => attempt.verify(terminal, self.recorded_unix_ms),
            (State::Skipped { reason, at_unix_ms }, Err(expected))
                if reason == expected && *at_unix_ms == self.recorded_unix_ms =>
            {
                Ok(())
            }
            (State::Skipped { reason, at_unix_ms }, Ok(_))
                if *at_unix_ms >= self.recorded_unix_ms
                    && match reason {
                        Skip::Expired => *at_unix_ms >= terminal.deadline,
                        Skip::Cancelled | Skip::LocalOnly => true,
                        _ => false,
                    } =>
            {
                Ok(())
            }
            _ => Err(invalid()),
        }
    }

    pub fn description(&self) -> String {
        match &self.state {
            State::Ready => "worker pending".into(),
            State::Skipped { reason, .. } => format!("skipped, {reason}"),
            State::Attempt(attempt) => attempt.completion.as_ref().map_or_else(
                || "intent recorded, completion pending".into(),
                |done| done.disposition.describe(),
            ),
        }
    }

    pub fn audit(&self) -> String {
        let mut text = format!(
            "Synthesis    brief-v1, {}\nHistory      {}",
            self.description(),
            self.history_sha256
        );

        if let Some(attempt) = self.attempt() {
            text.push_str(&attempt.audit());
        }

        text
    }
}

fn invalid() -> Error {
    Error::Invalid("inconsistent synthesis checkpoint or terminal history".into())
}
