//! Losing a reply, rejecting a witness and losing the owner are different
//! facts. Preserve the last acknowledged checkpoint in all three cases.

use super::super::{go, hash};
use super::{
    End, Failure, Owner, Request, Result, State, Ticket, TransactionBehavior, planning, replay,
    require,
};

impl Owner<'_> {
    pub(in super::super) fn progress(
        &self,
        ticket: &Ticket,
        request: Request<'_>,
        row: &go::Row,
    ) -> Result<()> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = self.load(&tx, ticket)?;
        let (intent, earlier) = state.intents.split_last_mut().ok_or(Failure::Missing)?;
        require(
            intent.attempt == request.attempt && intent.receipt.is_none() && state.closed.is_none(),
            "no pending guard dispatch",
        )?;
        // A later deadline can take precedence over a completed drain.
        // Verify the counters before acknowledging that transition.
        let terms = &state.consent.terms;
        let (_, at_us) = self.timestamp()?;
        let interval = intent.interval.as_mut().ok_or(Failure::Missing)?;
        let accepted = at_us.is_some_and(|at| interval.accepts(row, at))
            && replay::check_progress(terms, earlier, request, row).is_ok()
            && intent
                .progress
                .as_deref()
                .is_none_or(|old| row.extends(old));

        if accepted {
            interval.checkpoint_us = at_us;
            intent.progress = Some(Box::new(row.clone()));
        } else {
            state.end = Some(self.rejected(row, request)?);
        }

        state.save(&tx, None)?;
        tx.commit()?;
        require(accepted, "foreign guard progress")
    }

    fn rejected(&self, row: &go::Row, request: Request<'_>) -> Result<End> {
        // Even rejected bytes must respect the retained stream ceilings.
        let policy = self.trust.policy.as_ref().ok_or(Failure::Missing)?;
        let bounded = row.bounded(request.input_sha256.is_none(), &policy.pins);
        Ok(End::InvalidGuard {
            at_ms: self.timestamp()?.0,
            sha256: hash(row)?,
            row: bounded.then(|| Box::new(row.clone())),
        })
    }

    pub(in super::super) fn delivery(
        &self,
        ticket: &Ticket,
        request: Request<'_>,
        result: go::Result<go::Row>,
    ) -> Result<Vec<u8>> {
        let row = match result {
            Ok(row) => row,
            Err(error) => {
                let end = if matches!(error, go::Error::Unsent) {
                    End::Unsent {
                        at_ms: self.timestamp()?.0,
                    }
                } else {
                    End::DeliveryLost
                };

                self.interrupt(ticket, end)?;
                return Err(error.into());
            }
        };

        let policy = self.trust.policy.as_ref().ok_or(Failure::Missing)?;
        let boundary = policy.boundary.as_ref().ok_or(Failure::Missing)?;

        let raw = match row.record(&boundary.selection.candidate, &policy.pins, request) {
            Ok(raw) => raw,
            Err(error) => {
                self.interrupt(ticket, self.rejected(&row, request)?)?;
                return Err(error.into());
            }
        };

        self.progress(ticket, request, &row)?;
        Ok(raw)
    }

    fn interrupt(&self, ticket: &Ticket, reason: End) -> Result<()> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = self.load(&tx, ticket)?;
        state.end = Some(reason);
        state.save(&tx, None)?;
        tx.commit()?;
        Ok(())
    }

    pub(in super::super) fn finish(
        &self,
        ticket: &Ticket,
        result: go::Result<go::Closed>,
    ) -> Result<()> {
        let closed = result
            .map_err(Failure::from)
            .and_then(|closed| self.close(ticket, closed));

        if closed.is_err() {
            // Never replace a prior rejected receipt or a withdrawal.
            self.interrupt(ticket, End::DisposalLost)?;
        }

        closed
    }

    fn close(&self, ticket: &Ticket, closed: go::Closed) -> Result<()> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = State::load(&tx, &ticket.preparation, &ticket.id)?;
        require(
            self.lock.current()
                && state.owner == self.identity
                && state.consent.sha256 == ticket.commitment
                && closed.confirmed(&ticket.id)
                && state.closed.is_none()
                && state.held(),
            "wrong guard",
        )?;
        state.closed = Some(closed);
        state.save(&tx, None)?;
        tx.commit()?;
        Ok(())
    }
}
