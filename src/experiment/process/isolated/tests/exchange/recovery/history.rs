//! Rebuild what is known without a runner. Only the checker can advance
//! past a receipt, and only an independently replayable bundle has a verdict.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::*;
use crate::experiment::execution::diagnostics::Diagnostics;
use crate::experiment::execution::{Cleanup, Status};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Fact {
    Claim {
        manifest: String,
        home: Vec<u8>,
        deadline_ms: u64,
    },
    Dispatch(String),
    Started(i32),
    Received(Box<Receipt>),
    ProbeCompleted(probe::Completion),
    Bundle(String),
    Disposal(Disposal),
    Cleaned(bool),
    SimulatedClear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Disposal {
    NoArtifact,
    Released,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    pub raw: String,
    pub sha256: String,
    pub diagnostics: Diagnostics,
}

impl Receipt {
    pub fn copy(delivery: &Delivery) -> Result<Self> {
        Ok(Self {
            raw: str::from_utf8(&delivery.bytes)
                .map_err(|_| Error::Damaged)?
                .into(),
            sha256: digest(&delivery.bytes),
            diagnostics: delivery.notes.runner.clone().ok_or(Error::Damaged)?,
        })
    }

    fn status(&self) -> &'static str {
        match Record::decode(self.raw.as_bytes()) {
            Ok(r) if r.status == Status::Uncertain => "uncertain · record verified",
            Ok(r) if r.clean() => "completed · record verified",
            Ok(_) => "stopped · record verified",
            Err(_) => "invalid record",
        }
    }

    pub(super) fn delivery(&self) -> Delivery {
        Delivery {
            bytes: self.raw.as_bytes().to_owned(),
            notes: Notes {
                io: None,
                runner: Some(self.diagnostics.clone()),
            },
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    spent: BTreeSet<String>,
    pub checks: Vec<Check>,
}

impl History {
    pub fn apply(&mut self, number: i64, fact: Fact) -> Result<()> {
        let Fact::Claim {
            manifest,
            home,
            deadline_ms,
        } = fact
        else {
            return self.checks.last_mut().ok_or(Error::Damaged)?.advance(fact);
        };

        if self.checks.last().is_some_and(Check::held) {
            return Err(Error::Held);
        }

        let evidence = Evidence::from_frozen(&manifest)?;
        let ids: Vec<_> = evidence.attempts().map(str::to_owned).collect();

        if ids.iter().any(|id| self.spent.contains(id)) {
            return Err(Error::Spent);
        }

        let first = ids.first().ok_or(Error::Damaged)?.clone();
        self.spent.extend(ids.iter().cloned());
        self.checks.push(Check {
            owner: number,
            manifest,
            home,
            deadline_ms,
            ids,
            due: Due::Dispatch(first),
            groups: vec![],
            records: vec![],
            probe: None,
            bundle: None,
            disposal: None,
            cleanup: None,
            cleared: false,
        });
        Ok(())
    }
}

enum Due {
    Dispatch(String),
    Receipt,
    Bundle(String),
    Disposal,
    Cleanup,
    Stopped,
}

/// A dispatch opens a possible launch, even with no group yet. Group lists
/// and receipts are prefixes of the same frozen sequence of attempt IDs.
pub(super) struct Check {
    pub owner: i64,
    manifest: String,
    pub home: Vec<u8>,
    pub deadline_ms: u64,
    pub ids: Vec<String>,
    due: Due,
    pub groups: Vec<Vec<i32>>,
    pub records: Vec<Receipt>,
    pub probe: Option<probe::Completion>,
    pub bundle: Option<(String, Replay)>,
    pub disposal: Option<Disposal>,
    pub cleanup: Option<bool>,
    pub cleared: bool,
}

impl Check {
    pub fn frozen(&self) -> &str {
        &self.manifest
    }

    pub fn held(&self) -> bool {
        !self.cleared
            && (matches!(self.disposal, None | Some(Disposal::Failed))
                || self.cleanup != Some(true))
    }

    pub fn unresolved(&self) -> Option<&str> {
        if self.probe.is_none()
            && self.held()
            && (self.groups.len() > self.records.len() || !self.settled())
        {
            self.groups
                .len()
                .checked_sub(1)
                .map(|i| self.ids[i].as_str())
        } else {
            None
        }
    }

    pub fn observed(&self, index: usize) -> Option<&'static str> {
        if index == 0 && self.probe.is_some() {
            return Some("probe completed · no evaluator record");
        }

        match (self.records.get(index), self.groups.get(index)) {
            (Some(receipt), _) => Some(receipt.status()),
            (None, Some(groups)) if groups.is_empty() => Some("intent · launch possible"),
            (None, Some(_)) => Some("launch recorded · no completion record"),
            (None, None) => None,
        }
    }

    fn advance(&mut self, fact: Fact) -> Result<()> {
        match (&self.due, fact) {
            (_, Fact::SimulatedClear) if self.held() => {
                self.cleared = true;
                self.due = Due::Stopped;
            }
            (Due::Dispatch(next), Fact::Dispatch(id))
                if *next == id && self.ids.get(self.groups.len()) == Some(&id) =>
            {
                self.groups.push(vec![]);
                self.due = Due::Receipt;
            }
            (Due::Receipt, Fact::Started(group)) => self.started(group)?,
            (Due::Receipt, Fact::ProbeCompleted(completion)) if self.records.is_empty() => {
                completion.verify(&self.manifest, &self.groups)?;
                self.probe = Some(completion);
                self.due = Due::Stopped;
            }
            (Due::Receipt, Fact::Received(receipt)) => {
                self.due = self.verify(&receipt)?;
                self.records.push(*receipt);
            }
            (Due::Bundle(expected), Fact::Bundle(raw)) => {
                let verified = replay(raw.as_bytes(), expected)?;
                self.bundle = Some((raw, verified));
                self.due = Due::Disposal;
            }
            (Due::Disposal, Fact::Disposal(result)) if self.expected(result) => {
                self.disposal = Some(result);
                self.due = Due::Cleanup;
            }
            (Due::Cleanup, Fact::Cleaned(ok)) if !ok || self.settled() => {
                self.cleanup = Some(ok);
                self.due = Due::Stopped;
            }
            _ => return Err(Error::Damaged),
        }

        Ok(())
    }

    fn started(&mut self, group: i32) -> Result<()> {
        let limit = if self.records.is_empty() { 2 } else { 1 };
        let groups = self.groups.last_mut().ok_or(Error::Damaged)?;

        if group <= 0 || groups.len() >= limit {
            return Err(Error::Damaged);
        }

        groups.push(group);
        Ok(())
    }

    // An uncertain receipt stops dispatch and so can only be the last.
    fn settled(&self) -> bool {
        self.records.last().is_some_and(|last| {
            Record::decode(last.raw.as_bytes()).is_ok_and(|r| r.cleanup != Cleanup::Unknown)
        })
    }

    fn expected(&self, disposal: Disposal) -> bool {
        self.records
            .first()
            .and_then(|first| Record::decode(first.raw.as_bytes()).ok())
            .is_some_and(|build| {
                build.artifact_sha256.is_none() == (disposal == Disposal::NoArtifact)
            })
    }

    // Run the same admission walk over the exact prefix. A request for
    // another record is a stopping point, never a synthetic v1 response.
    fn verify(&self, receipt: &Receipt) -> Result<Due> {
        let groups = self.groups.last().ok_or(Error::Damaged)?;
        let launches = receipt.diagnostics.launches.iter().map(|l| l.group);

        if digest(receipt.raw.as_bytes()) != receipt.sha256 || launches.ne(groups.iter().copied()) {
            return Err(Error::Damaged);
        }

        let evidence = Evidence::from_frozen(&self.manifest)?;
        let mut saved = self.records.iter().chain([receipt]);
        let result = evidence.submit(&mut Ledger::default(), |request, _| {
            saved
                .next()
                .map(Receipt::delivery)
                .ok_or_else(|| Error::Awaiting(request.attempt.into()))
        });

        match result {
            Err(Error::Awaiting(id)) => Ok(Due::Dispatch(id)),
            Ok((bytes, _)) if saved.next().is_none() => Ok(Due::Bundle(digest(&bytes))),
            Ok(_) => Err(Error::Damaged),
            Err(e) => Err(e),
        }
    }
}
