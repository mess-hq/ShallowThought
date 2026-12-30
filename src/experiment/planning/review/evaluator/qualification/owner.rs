//! Every transition uses a fresh connection. SQLite orders each commit
//! with withdrawal, other confirmations and updates to the same draft.

mod guard;

use std::sync::{Arc, atomic::Ordering};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{
    Association, Failure, Result, Signals, digest, go, planning, replay, require,
    storage::{self, End, Intent, Interval, Receipt, State},
    terms::{Confirmation, Terms},
};
use crate::experiment::{
    controls::{Evidence, Request},
    execution::Cleanup,
    planning::review::slot_free,
    service::HomeLock,
};

enum Step<'a> {
    Begin(Request<'a>),
    Receive(&'a str, &'a [u8]),
    Publish(&'a [u8]),
}

/// A ticket identifies a committed claim. A terminal's confirmation
/// alone cannot dispatch anything, even on the first owner.
#[derive(Debug)]
pub(in super::super) struct Ticket {
    pub id: String,
    pub preparation: String,
    commitment: String,
}

pub(in super::super) struct Owner<'a> {
    lock: Arc<HomeLock>,
    identity: String,
    trust: &'a Association,
    signals: &'a Signals,
}

impl<'a> Owner<'a> {
    pub(super) fn service(
        lock: &Arc<HomeLock>,
        identity: &str,
        trust: &'a Association,
        signals: &'a Signals,
    ) -> Self {
        Self {
            lock: Arc::clone(lock),
            identity: identity.into(),
            trust,
            signals,
        }
    }

    #[cfg(test)]
    pub(in super::super) fn acquire(
        lock: HomeLock,
        trust: &'a Association,
        signals: &'a Signals,
    ) -> Result<Self> {
        require(lock.current(), "home changed")?;
        recover(&mut planning::open(lock.dir())?)?;
        let identity = super::store::random_id(&planning::open(lock.dir())?)?;
        Ok(Self {
            lock: Arc::new(lock),
            identity,
            trust,
            signals,
        })
    }

    #[cfg(test)]
    pub(in super::super) fn elapse(&self, elapsed: u64) {
        self.signals.ms.fetch_add(elapsed, Ordering::SeqCst);
    }

    pub fn admit(&self, confirmation: &Confirmation) -> Result<Ticket> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        require(self.lock.current(), "home changed")?;
        slot_free(&tx)?;
        let previous = storage::previous(&tx, &self.trust.preparation)?;
        let id = &confirmation.record.terms.id;
        let (terms, manifest) = self.trust.derive(&tx, id, previous)?;
        let consent = confirmation.verify(&terms)?;
        let state = State {
            consent: consent.clone(),
            owner: self.identity.clone(),
            admitted_ms: self.timestamp()?.0,
            manifest,
            intents: Vec::new(),
            end: None,
            closed: None,
        };
        state.insert(&tx)?;
        require(
            self.trust
                .policy
                .as_ref()
                .is_some_and(|policy| policy.available())
                && self.signals.stopped(&terms).is_none()
                && self.lock.current(),
            "cancelled or expired",
        )?;
        tx.commit()?;
        Ok(Ticket {
            id: terms.id,
            preparation: terms.preparation,
            commitment: consent.sha256.clone(),
        })
    }

    pub(in super::super) fn assignment(&self, ticket: &Ticket) -> Result<Evidence> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction()?;
        let state = self.load(&tx, ticket)?;
        Ok(Evidence::from_frozen(&state.manifest)?)
    }

    pub(in super::super) fn intent(&self, ticket: &Ticket, request: Request<'_>) -> Result<()> {
        self.advance(ticket, Step::Begin(request))
    }

    pub(in super::super) fn publish(&self, ticket: &Ticket, bytes: &[u8]) -> Result<()> {
        self.advance(ticket, Step::Publish(bytes))
    }

    pub fn receive(&self, ticket: &Ticket, attempt: &str, bytes: &[u8]) -> Result<()> {
        self.advance(ticket, Step::Receive(attempt, bytes))
    }

    fn load(&self, db: &Connection, ticket: &Ticket) -> Result<State> {
        let state = State::load(db, &ticket.preparation, &ticket.id)?;
        require(
            self.lock.current()
                && state.end.is_none()
                && state.owner == self.identity
                && state.consent.sha256 == ticket.commitment,
            "stale owner or spent claim",
        )?;
        Ok(state)
    }

    // Admission verified the exact policy and grant origin. Keep the
    // milliseconds and grant offset from a single sample at every write.
    fn timestamp(&self) -> Result<(u64, Option<u64>)> {
        let policy = self.trust.policy.as_ref().ok_or(Failure::Missing)?;
        let Some(boundary) = &policy.boundary else {
            return Ok((self.signals.now(), None));
        };
        let us = self
            .signals
            .elapsed_us(policy.pins.mode, boundary.origin())
            .ok_or(go::Error::Lost)?;
        let ms = boundary
            .issued_ms
            .checked_add(us / 1000)
            .ok_or(go::Error::Lost)?;
        Ok((ms, Some(us)))
    }

    fn advance(&self, ticket: &Ticket, step: Step<'_>) -> Result<()> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = self.load(&tx, ticket)?;
        let terms = &state.consent.terms;
        // A damaged predecessor ends authority, just like a failed
        // handoff. It cannot undo an already committed intent.
        let current = storage::predecessor(&tx, &ticket.preparation, &ticket.id)
            .and_then(|previous| self.trust.derive(&tx, &ticket.id, previous));
        let intact =
            current.is_ok_and(|(now, manifest)| now == *terms && manifest == state.manifest);

        match step {
            Step::Begin(request) => {
                require(state.closed.is_none(), "guard retired")?;
                replay::check_next(&state, request)?;
            }
            Step::Publish(bytes) => require(
                replay::rebuild(&state)?.as_deref() == Some(bytes),
                "unverified bundle",
            )?,
            _ => {}
        }

        let available = self.trust.policy.as_ref().is_some_and(|p| p.available());
        let (at_ms, offset) = self.timestamp()?;
        let stop = self
            .signals
            .stopped(terms)
            .or_else(|| (at_ms >= terms.budget.deadline_ms).then_some(End::Expired))
            .or_else(|| (!intact || !available).then_some(End::Retired));
        let late = stop.is_some();
        let mut bundle = None;
        state.end = stop;

        match step {
            // A withdrawal cannot unsend a committed intent. Keep the
            // actual receipt, including late bytes, for history only.
            Step::Receive(attempt, raw) => {
                let intent = state.intents.last().ok_or(Failure::Missing)?;
                require(
                    intent.attempt == attempt && intent.receipt.is_none(),
                    "duplicate or unassigned reply",
                )?;

                if let Err(error) = state.observe(at_ms, offset, late, raw) {
                    state.end = Some(End::Rejected {
                        at_ms,
                        raw: raw.to_vec(),
                    });
                    state.save(&tx, None)?;
                    tx.commit()?;
                    return Err(error);
                }
            }
            Step::Begin(_) | Step::Publish(_) if late => {}
            Step::Begin(request) => {
                state.intents.push(Intent {
                    attempt: request.attempt.into(),
                    at_ms,
                    receipt: None,
                    progress: None,
                    interval: offset.map(Interval::new),
                });
            }
            Step::Publish(bytes) => {
                state.end = Some(End::Published {
                    bundle_sha256: digest(bytes),
                });
                bundle = Some(bytes);
            }
        }

        state.save(&tx, bundle)?;
        tx.commit()?;
        require(!late && state.end != Some(End::Uncertain), "stopped")
    }
}

impl State {
    fn observe(&mut self, at_ms: u64, offset: Option<u64>, late: bool, raw: &[u8]) -> Result<()> {
        let intent = self.intents.last_mut().ok_or(Failure::Missing)?;
        let receipt = Receipt {
            at_ms,
            raw: std::str::from_utf8(raw)
                .map_err(|_| Failure::Refused("capture"))?
                .into(),
            late,
        };

        // Even a late observation can leave an effect unresolved.
        if receipt.verify(intent.at_ms)? == Cleanup::Unknown {
            self.end = Some(End::Uncertain);
        }

        if let Some(interval) = &mut intent.interval {
            interval.receipt_us = offset;
        }

        intent.receipt = Some(receipt);

        if let Err(error) = replay::rebuild(self) {
            // Preserve a foreign or malformed response separately. Only
            // a matching execution record can discharge this intent.
            let last = self.intents.last_mut().ok_or(Failure::Missing)?;
            last.receipt = None;

            if let Some(interval) = &mut last.interval {
                interval.receipt_us = None;
            }

            return Err(error);
        }

        Ok(())
    }
}

impl Signals {
    pub(super) fn stopped(&self, terms: &Terms) -> Option<End> {
        if self.cancelled.load(Ordering::SeqCst) {
            Some(End::Cancelled)
        } else if self.now() >= terms.budget.deadline_ms
            || (terms.assignment.pins.mode == crate::experiment::execution::Mode::Isolated
                && terms.boundary.as_ref().is_none_or(|b| {
                    go::tick_us()
                        .checked_sub(b.issued_tick)
                        .is_none_or(|t| t >= go::WINDOW_MS * 1000)
                }))
        {
            Some(End::Expired)
        } else {
            None
        }
    }
}

/// Only a successor with the real home lock can declare the previous
/// owner lost. Unknown effects retain the slot, even across more restarts.
pub(in super::super) fn recover(db: &mut Connection) -> Result<()> {
    if !storage::installed(db)? {
        return Ok(());
    }

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let held: Option<(String, String)> = tx
        .query_row(
            "SELECT id,preparation FROM simulations WHERE held=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((id, preparation)) = held else {
        return require(!storage::held(&tx)?, "lost claim");
    };
    let mut state = State::load(&tx, &preparation, &id)?;

    if state.end.is_none() {
        // A confirmed cleanup can free the slot only if the retained
        // receipt belongs to this grant, phase, input and artifact.
        state.verified(&tx)?;
        state.end = Some(End::Lost);
        state.save(&tx, None)?;
        tx.commit()?;
    }

    Ok(())
}
