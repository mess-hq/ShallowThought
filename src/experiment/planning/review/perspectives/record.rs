//! One authorized round. Each agent has at most one attempt, recorded in
//! the order asked. Finishing order never changes who said what.

use serde::{Deserialize, Serialize};

use super::{
    super::{Error, Review, Stamp, invalid},
    contract::{Basis, GRANT, Material, Reply, Request, Validation},
    terms::{Assignment, Terms},
};
use crate::experiment::{
    investigation::research::FailureKind,
    planning::{
        Grant, digest, hash, hex,
        record::{Completion, Stop},
    },
    worker::ReadOnlyReply,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    pub id: String,
    pub number: i64,
    pub question: String,
    /// One digest for the whole round, because every agent gets one input.
    pub stdin_sha256: String,
    pub schema_sha256: String,
    pub terms: Terms,
}

impl Inputs {
    pub fn new(
        id: String,
        number: i64,
        request: &Request,
        question: &str,
        terms: Terms,
    ) -> Result<Self, Error> {
        Ok(Self {
            id,
            number,
            question: question.into(),
            stdin_sha256: hash(request)?,
            schema_sha256: schema_sha256(request.material().basis()),
            terms,
        })
    }

    pub fn grant(&self, stamp: &Stamp) -> Result<Grant, Error> {
        Ok(Grant {
            name: GRANT.into(),
            inputs_sha256: hash(&(stamp, self))?,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub version: u32,
    pub stamp: Stamp,
    pub inputs: Inputs,
    pub grant: Grant,
    pub owner: String,
    pub build: String,
    pub accepted_ms: u64,
    pub deadline_ms: u64,
    /// Attempt N belongs to assignment N. A missing one never started.
    pub attempts: Vec<Attempt>,
    pub stop: Option<Stop>,
}

impl Record {
    pub fn next(&self) -> Option<usize> {
        let next = self.attempts.len();
        (self.stop.is_none() && next < self.inputs.terms.assignments.len()).then_some(next)
    }

    pub fn outstanding(&self) -> bool {
        self.attempts.iter().any(|a| a.completion.is_none())
    }

    pub fn held(&self) -> bool {
        self.stop != Some(Stop::Accounted) && (self.outstanding() || self.next().is_some())
    }

    /// A round without its owner starts nothing more. Any open attempt may
    /// have been billed, so a person has to account for it.
    pub fn interrupted(&self) -> Option<Stop> {
        if self.outstanding() {
            Some(Stop::Uncertain)
        } else if self.next().is_some() {
            Some(Stop::Interrupted)
        } else {
            self.stop
        }
    }

    pub fn cancel(&mut self) -> Result<(), Error> {
        if !self.held() {
            return Err(invalid("this round already settled. Reload to read it"));
        }

        if self.stop.is_some() {
            return Err(invalid("this round is already stopping. Reload to check"));
        }

        self.stop = Some(Stop::Cancelled);
        Ok(())
    }

    pub fn account(&mut self) -> Result<(), Error> {
        if self.stop != Some(Stop::Uncertain) || !self.outstanding() {
            return Err(unsettled());
        }

        self.stop = Some(Stop::Accounted);
        Ok(())
    }

    pub fn begin(&mut self, index: usize, now: u64) -> Result<(), Error> {
        if self.next() != Some(index) || now >= self.deadline_ms {
            return Err(damaged());
        }

        // Without a login check, launching the process sends the prompt.
        let checked = self.inputs.terms.assignments[index].checks_login();
        self.attempts.push(Attempt {
            started_ms: now,
            sent_ms: (!checked).then_some(now),
            completion: None,
            late: false,
        });
        Ok(())
    }

    pub fn sent(&mut self, index: usize, now: u64) -> Result<(), Error> {
        let attempt = self.open(index)?;

        if attempt.sent_ms.is_some() {
            return Err(damaged());
        }

        attempt.sent_ms = Some(now);
        Ok(())
    }

    pub fn complete(
        &mut self,
        index: usize,
        request: &Request,
        reply: ReadOnlyReply,
        elapsed_ms: u64,
        now: u64,
        expired: bool,
    ) -> Result<(), Error> {
        let deadline = self.deadline_ms;
        let stopped = self.stop.is_some();
        let attempt = self.open(index)?;
        let validation = reply.message.as_ref().map_or(Validation::Failed, |text| {
            request.material().validate(text).0
        });
        let done = Completion {
            elapsed_ms,
            settled_ms: now,
            status: reply.status,
            observation: reply.observation,
            preflight_confirmed: reply.preflight_confirmed,
            message: reply.message,
            validation,
        };
        let expired = expired || done.late(attempt.started_ms, deadline);
        attempt.late = stopped || expired;
        attempt.completion = Some(done);

        if expired && !stopped {
            self.stop = Some(Stop::Expired);
        }

        Ok(())
    }

    fn open(&mut self, index: usize) -> Result<&mut Attempt, Error> {
        self.attempts
            .get_mut(index)
            .filter(|a| a.completion.is_none())
            .ok_or_else(damaged)
    }

    /// Everything the record can establish about itself.
    pub fn check(&self) -> Result<(), Error> {
        let inputs = &self.inputs;
        let terms = &inputs.terms;

        if self.version != 1 {
            return Err(invalid(
                "unsupported perspectives record version. Use the tho build that wrote it",
            ));
        }

        let sound = inputs
            .id
            .strip_prefix("round-")
            .is_some_and(|id| hex(id, 32))
            && inputs.number >= 1
            && terms.consistent()
            && Basis::ALL
                .into_iter()
                .any(|basis| inputs.schema_sha256 == schema_sha256(basis))
            && self.grant == inputs.grant(&self.stamp)?
            && !self.owner.is_empty()
            && !self.build.is_empty()
            && self.deadline_ms.checked_sub(self.accepted_ms) == terms.seconds.checked_mul(1000)
            && self.attempts.len() <= terms.assignments.len()
            && self
                .attempts
                .iter()
                .zip(&terms.assignments)
                .all(|(attempt, assignment)| {
                    attempt.consistent(assignment, self.accepted_ms, self.deadline_ms)
                })
            && match self.stop {
                Some(Stop::Uncertain | Stop::Accounted) => self.outstanding(),
                Some(Stop::Interrupted) => {
                    !self.outstanding() && self.attempts.len() < terms.assignments.len()
                }
                Some(Stop::Cancelled | Stop::Expired) => true,
                None => !self.attempts.iter().any(|a| a.late),
            };

        if sound { Ok(()) } else { Err(damaged()) }
    }

    /// The plan supplies the frozen input. Check every retained reply
    /// against that material again, independent of today's settings.
    pub fn belongs(&self, review: &Review) -> Result<(), Error> {
        let request = Request::new(review, &self.inputs.question);
        let material = request.material();
        let bound = self.inputs.schema_sha256 == schema_sha256(material.basis());
        let stamp = &self.stamp;

        // An earlier development build asked for source quotes here, which
        // no reply could give. Its input can no longer be rebuilt.
        if material.basis() == Basis::Brief && !bound {
            return Err(invalid(
                "this round about a brief without excerpts used earlier citation rules. Read it with the tho build that saved it. To ask again, request a fresh proposal",
            ));
        }

        let matches = stamp.source == review.source
            && review
                .revision(stamp.revision)
                .is_some_and(|r| r.sha256 == stamp.plan_sha256)
            && bound
            && self.inputs.stdin_sha256 == hash(&request)?
            && self
                .attempts
                .iter()
                .filter_map(|a| a.completion.as_ref())
                .all(|done| {
                    done.validation
                        == done
                            .message
                            .as_ref()
                            .map_or(Validation::Failed, |text| material.validate(text).0)
                });

        if matches { Ok(()) } else { Err(damaged()) }
    }

    /// Only a reply that settled in time under a live grant counts.
    pub fn reply(&self, index: usize, review: &Review) -> Option<Reply> {
        let attempt = self.attempts.get(index).filter(|a| !a.late)?;
        let text = attempt.completion.as_ref()?.message.as_ref().ok()?;
        Material::of(review).validate(text).1
    }

    pub fn exposure(&self, index: usize) -> Exposure {
        let Some(attempt) = self.attempts.get(index) else {
            return Exposure::Unstarted;
        };

        let launched = attempt
            .completion
            .as_ref()
            .is_none_or(|done| !matches!(done.message, Err(FailureKind::Launch)));

        if attempt.sent_ms.is_some() && launched {
            Exposure::Possible
        } else {
            Exposure::Unsent
        }
    }
}

fn schema_sha256(basis: Basis) -> String {
    digest(basis.schema().as_bytes())
}

impl Assignment {
    pub fn checks_login(&self) -> bool {
        self.recipient
            .runtime
            .read_only()
            .is_some_and(|info| info.login_check.is_some())
    }

    pub fn model(&self) -> &str {
        self.recipient
            .runtime
            .live()
            .map_or("unknown", |live| live.model)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    pub started_ms: u64,
    /// Saved before the prompt can leave. Without it, a lost attempt got no
    /// further than its login check.
    pub sent_ms: Option<u64>,
    pub completion: Option<Completion<Validation>>,
    /// Settled after cancellation or expiry. Kept, but never counted.
    pub late: bool,
}

impl Attempt {
    fn consistent(&self, assignment: &Assignment, accepted: u64, deadline: u64) -> bool {
        let checked = assignment.checks_login();

        if !(accepted..deadline).contains(&self.started_ms)
            || (!checked && self.sent_ms != Some(self.started_ms))
        {
            return false;
        }

        let Some(done) = &self.completion else {
            return !self.late;
        };

        let confirmed = done.preflight_confirmed == Some(true);
        let launch = matches!(done.message, Err(FailureKind::Launch));
        let sent = !checked
            || match self.sent_ms {
                Some(_) => confirmed,
                None => !confirmed || launch,
            };

        sent && done.consistent(&assignment.recipient.runtime)
            && (self.late || !done.late(self.started_ms, deadline))
    }
}

/// What one assignment may have cost, from the durable record alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Exposure {
    Unstarted,
    Unsent,
    Possible,
}

pub(super) fn unsettled() -> Error {
    invalid("no unsettled perspectives round to account for. Reopen the plan")
}

pub(super) fn damaged() -> Error {
    invalid("damaged perspectives record. Preserve the private history. The plan is unaffected")
}
