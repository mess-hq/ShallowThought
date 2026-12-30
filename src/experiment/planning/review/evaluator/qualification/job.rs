//! A confirmation crosses the local socket. No source, input or command
//! does. Resolve all three from the selected home under the owner's lock.

use std::sync::{Arc, atomic::Ordering};

use super::{
    Association, Confirmation, Error, Failure, Policy, Result, Signals, controls, digest, go,
    owner::{Owner, Ticket},
    planning, require,
};
use crate::experiment::{execution::Mode, planning::invalid, service::HomeLock};

pub(in crate::experiment::planning) struct Job {
    pub draft: String,
    lock: Arc<HomeLock>,
    identity: String,
    host: Association,
    signals: Signals,
    ticket: Ticket,
    source: String,
}

impl Job {
    pub fn admit(
        lock: &Arc<HomeLock>,
        confirmed: Confirmation,
        identity: &str,
    ) -> std::result::Result<Self, Error> {
        let terms = &confirmed.record.terms;
        let boundary = terms
            .boundary
            .as_ref()
            .ok_or_else(|| invalid("a fresh isolated qualification preview is required"))?;
        let selection = go::reviewed(lock.dir()).map_err(invalid)?;
        let policy = Policy::installed(
            lock.dir(),
            boundary.issued_ms,
            boundary.issued_tick,
            selection,
            go::reviewed,
        )
        .map_err(refused)?;
        Self::claim(
            lock,
            &confirmed,
            identity,
            policy,
            Signals::system().map_err(refused)?,
        )
        .map_err(refused)
    }

    pub(in super::super) fn claim(
        lock: &Arc<HomeLock>,
        confirmed: &Confirmation,
        identity: &str,
        policy: Policy,
        signals: Signals,
    ) -> Result<Self> {
        let terms = &confirmed.record.terms;
        let boundary = terms
            .boundary
            .as_ref()
            .ok_or(Failure::Refused("no boundary"))?;
        require(
            boundary.issued_ms <= signals.now() && policy.boundary.as_ref() == Some(boundary),
            "future or different preview",
        )?;
        let host = Association::bound(&terms.basis.source.proposal, &terms.preparation, policy);
        let owner = Owner::service(lock, identity, &host, &signals);
        let review = super::events::load(&planning::open(lock.dir())?, &host.proposal)?;
        let source = host.source(&review, &terms.draft.source_sha256)?;
        let ticket = owner.admit(confirmed)?;
        Ok(Self {
            draft: terms.basis.source.draft.clone(),
            lock: Arc::clone(lock),
            identity: identity.into(),
            host,
            signals,
            ticket,
            source,
        })
    }

    #[cfg(test)]
    pub(in super::super) fn clock(&self) -> &std::sync::atomic::AtomicU64 {
        &self.signals.ms
    }

    pub fn cancel(&self) -> std::result::Result<(), Error> {
        self.signals.cancelled.store(true, Ordering::Release);
        Ok(())
    }

    pub fn run(&self) -> std::result::Result<(), Error> {
        self.start().map_err(refused)
    }

    fn start(&self) -> Result<()> {
        let policy = self.host.policy.as_ref().ok_or(Failure::Missing)?;
        let boundary = policy.boundary.as_ref().ok_or(Failure::Missing)?;
        require(
            policy.pins.mode == Mode::Isolated,
            "simulation cannot launch",
        )?;
        let mut runner = go::runner(
            self.lock.dir(),
            &self.ticket.id,
            &boundary.selection,
            boundary.origin(),
            go::WINDOW_MS,
            &self.signals.cancelled,
        )?;
        self.execute(runner.as_mut())
    }

    /// A terminal can go away at any point. The service thread owns the
    /// claim, guard, sealed handle and settlement through the final wait.
    pub(in super::super) fn execute(&self, runner: &mut dyn go::Runner) -> Result<()> {
        let owner = Owner::service(&self.lock, &self.identity, &self.host, &self.signals);
        let ticket = &self.ticket;
        let evidence = owner.assignment(ticket)?;
        let mut dispatched = false;
        let outcome = evidence.submit(&mut controls::Ledger::default(), |request, input| {
            let bytes = input.unwrap_or(&self.source);
            let expected = request.input_sha256.unwrap_or(request.source_sha256);
            require(
                digest(bytes.as_bytes()) == expected,
                "different phase input",
            )?;
            owner.intent(ticket, request)?;
            let mut witnessed = false;
            let mut reply = runner.dispatch(request, bytes, &mut |row| {
                witnessed = true;
                owner
                    .progress(ticket, request, row)
                    .map_err(|_| go::Error::Held)
            });

            // A checkpoint rules out a pre-dispatch refusal even if the
            // driver reports one. Preserve that intent as uncertain.
            if witnessed && matches!(reply, Err(go::Error::Unsent)) {
                reply = Err(go::Error::Lost);
            }

            dispatched |= !matches!(reply, Err(go::Error::Unsent));
            let raw = owner.delivery(ticket, request, reply)?;
            owner.receive(ticket, request.attempt, &raw)?;
            Ok::<_, Failure>(raw)
        });

        if dispatched {
            owner.finish(ticket, runner.finish())?;
        }

        let (bundle, _) = outcome?;
        owner.publish(ticket, &bundle)
    }
}

impl Association {
    pub(super) fn bound(proposal: &str, preparation: &str, policy: Policy) -> Self {
        Self {
            proposal: proposal.into(),
            preparation: preparation.into(),
            policy: Some(policy),
            #[cfg(test)]
            program: None,
            #[cfg(test)]
            reverse: false,
        }
    }

    pub(super) fn source(&self, review: &super::Review, expected: &str) -> Result<String> {
        let record = review
            .preparation(None)
            .filter(|r| r.inputs.id == self.preparation)
            .ok_or(Failure::Refused("submission replaced"))?;
        let draft = record.evaluator(review).ok_or(Failure::Missing)?;
        require(
            digest(draft.source.as_bytes()) == expected,
            "source changed",
        )?;
        Ok(draft.source)
    }
}

fn refused(_: Failure) -> Error {
    invalid(
        "Qualification stopped. Reopen evaluator checks for the saved decision and possible charges. Do not retry a lost receipt",
    )
}
