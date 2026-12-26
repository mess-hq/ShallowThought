//! Every transition uses a fresh connection. SQLite orders each commit
//! with withdrawal, other confirmations and updates to the same draft.

use std::time::{Duration, Instant};

use super::*;
use controls::{Evidence, Ledger, Request};
use storage::{Intent, Receipt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    BeforeIntent(usize),
    Intent(usize),
    Delivery(usize),
    Publication,
}

enum Step<'a> {
    Begin(Request<'a>),
    Receive(&'a str, &'a [u8]),
    Publish(&'a [u8]),
}

/// A ticket identifies a committed claim. A terminal's confirmation
/// alone cannot dispatch anything, even on the first owner.
#[derive(Debug)]
pub(super) struct Ticket {
    pub id: String,
    pub preparation: String,
    commitment: String,
}

pub(super) struct Owner<'a> {
    lock: HomeLock,
    identity: String,
    trust: &'a Association,
    signals: &'a Signals,
}

impl<'a> Owner<'a> {
    pub fn new(home: &'a Home) -> Self {
        // An unrelated fork in a parallel test can hold the previous
        // descriptor until exec. Only acquiring the lock permits recovery.
        let limit = Instant::now() + Duration::from_secs(15);

        loop {
            if let Some(owner) = Self::try_new(home) {
                return owner;
            }

            assert!(Instant::now() < limit, "home is still owned");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub fn try_new(home: &'a Home) -> Option<Self> {
        let lock = HomeLock::try_hold(&home.lab.home)?;
        recover(&lock).unwrap();
        Some(Self {
            lock,
            identity: store::random_id(&home.lab.db()).unwrap(),
            trust: &home.trust,
            signals: &home.signals,
        })
    }

    pub fn admit(&self, confirmation: &Confirmation) -> Result<Ticket> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        slot_free(&tx)?;
        let previous = storage::previous(&tx, &self.trust.preparation)?;
        let id = &confirmation.record.terms.id;
        let (terms, manifest) = self.trust.derive(&tx, id, previous)?;
        let consent = confirmation.verify(&terms)?;
        let state = State {
            consent: consent.clone(),
            owner: self.identity.clone(),
            admitted_ms: self.signals.now(),
            manifest,
            intents: Vec::new(),
            end: None,
        };
        state.insert(&tx)?;
        require(
            self.stopped(&terms, self.signals.now()).is_none(),
            "cancelled or expired",
        )?;
        tx.commit()?;
        Ok(Ticket {
            id: terms.id,
            preparation: terms.preparation,
            commitment: consent.sha256.clone(),
        })
    }

    pub fn drive(
        &self,
        ticket: &Ticket,
        double: &mut Double,
        mut pause: impl FnMut(Point) -> Result<()>,
    ) -> Result<()> {
        let state = self.load(&planning::open(self.lock.dir())?, ticket)?;
        let evidence = Evidence::from_frozen(&state.manifest)?;
        let mut position = 0;
        let (bundle, _) = evidence.submit(&mut Ledger::default(), |request, input| {
            pause(Point::BeforeIntent(position))?;
            // A committed intent is the first point where an effect is
            // possible. Even an immediate owner loss cannot free that ID.
            self.advance(ticket, Step::Begin(request))?;
            pause(Point::Intent(position))?;
            let (bytes, elapsed) = double.dispatch(request, input);
            self.signals.ms.fetch_add(elapsed, Ordering::SeqCst);
            pause(Point::Delivery(position))?;
            self.receive(ticket, request.attempt, &bytes)?;
            position += 1;
            Ok::<_, Failure>(bytes)
        })?;
        pause(Point::Publication)?;
        self.advance(ticket, Step::Publish(&bundle))
    }

    pub fn receive(&self, ticket: &Ticket, attempt: &str, bytes: &[u8]) -> Result<()> {
        self.advance(ticket, Step::Receive(attempt, bytes))
    }

    fn load(&self, db: &Connection, ticket: &Ticket) -> Result<State> {
        let state = State::load(db, &ticket.preparation, &ticket.id)?;
        require(
            state.end.is_none()
                && state.owner == self.identity
                && state.consent.sha256 == ticket.commitment,
            "stale owner or spent claim",
        )?;
        Ok(state)
    }

    fn advance(&self, ticket: &Ticket, step: Step<'_>) -> Result<()> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = self.load(&tx, ticket)?;
        let terms = &state.consent.terms;
        let current = self.trust.derive(&tx, &ticket.id, terms.previous.clone());
        let intact =
            current.is_ok_and(|(now, manifest)| now == *terms && manifest == state.manifest);
        let at_ms = self.signals.now();
        let stop = self
            .stopped(terms, at_ms)
            .or_else(|| (!intact).then_some(End::Retired));
        let late = stop.is_some();
        let mut bundle = None;
        state.end = stop;

        match step {
            // A withdrawal cannot unsend a committed intent. Keep the
            // actual receipt, including late bytes, for history only.
            Step::Receive(attempt, raw) => {
                let intent = state.intents.last_mut().ok_or(Failure::Missing)?;
                require(
                    intent.attempt == attempt && intent.receipt.is_none(),
                    "duplicate or unassigned reply",
                )?;
                let receipt = Receipt {
                    at_ms,
                    raw: std::str::from_utf8(raw)
                        .map_err(|_| Failure::Refused("capture"))?
                        .into(),
                    late,
                };

                // Even a late observation can leave an effect unresolved.
                // Retain the bytes and the hold beyond the ledger's lifetime.
                if receipt.unknown_cleanup()? {
                    state.end = Some(End::Uncertain);
                }

                intent.receipt = Some(receipt);
                // Validate the prefix before allowing another dispatch.
                replay::rebuild(&state)?;
            }
            Step::Begin(request) => {
                // Even a stop must belong to the next assigned attempt.
                // A duplicate cannot retire a pending receipt.
                let next = terms.assignment.attempts().nth(state.intents.len());
                require(
                    !state.pending() && next == Some(request.attempt),
                    "attempt out of order",
                )?;

                if !late {
                    state.intents.push(Intent {
                        attempt: request.attempt.into(),
                        at_ms,
                        receipt: None,
                    });
                }
            }
            Step::Publish(_) if late => {}
            Step::Publish(bytes) => {
                require(
                    replay::rebuild(&state)?.as_deref() == Some(bytes),
                    "unverified bundle",
                )?;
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

    fn stopped(&self, terms: &Terms, at_ms: u64) -> Option<End> {
        if self.signals.cancelled.load(Ordering::SeqCst) {
            Some(End::Cancelled)
        } else if at_ms >= terms.budget.deadline_ms {
            Some(End::Expired)
        } else {
            None
        }
    }
}

/// Only a successor with the real home lock can declare the previous
/// owner lost. Unknown effects retain the slot, even across more restarts.
pub(super) fn recover(lock: &HomeLock) -> Result<()> {
    let mut db = planning::open(lock.dir())?;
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
        state.end = Some(End::Lost);
        state.save(&tx, None)?;
        tx.commit()?;
    }

    Ok(())
}
