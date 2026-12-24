//! Commit the assessment, the optional worker intent and its settlement
//! independently. A late response cannot edit a completed investigation.

use std::time::Duration;

use super::{Error, Journal, Managed, Review, Status, Store, now_ms, random_id, worker};
use crate::experiment::investigation::synthesis::{
    Attempt, Checkpoint, Completion, Disposition, Request, Skip, Terminal,
};

impl Journal {
    pub fn pending_synthesis(&self) -> Option<&Attempt> {
        self.synthesis
            .as_ref()?
            .attempt()
            .filter(|a| a.completion.is_none())
    }

    pub fn synthesis_ready(&self) -> bool {
        self.synthesis.as_ref().is_some_and(|s| s.ready())
    }
}

impl Store {
    pub fn record_finding(&mut self, review: &Review) -> Result<(), Error> {
        self.verify_owner()?;

        if self.journal.synthesis.is_some() || self.journal.publication.is_some() {
            return Err(invalid());
        }

        let terminal = Terminal::journal(&self.journal, review)?;
        let mut next = self.journal.clone();
        next.synthesis = Some(Checkpoint::new(terminal, now_ms()?));
        self.commit_synthesis(next)
    }

    pub fn skip_synthesis(&mut self, reason: Skip) -> Result<(), Error> {
        self.verify_owner()?;
        let mut next = self.journal.clone();
        next.synthesis
            .as_mut()
            .ok_or_else(invalid)?
            .skip(reason, now_ms()?)?;
        self.commit_synthesis(next)
    }

    pub fn begin_synthesis(
        &mut self,
        owner: &str,
        launch: &worker::Launch,
    ) -> Result<(Attempt, Request), Error> {
        self.verify_owner()?;
        let j = &self.journal;

        if j.managed != Some(Managed::Open)
            || !j.synthesis_ready()
            || j.outstanding()
            || j.publication.is_some()
            || j.closed.is_some()
        {
            return Err(invalid());
        }

        worker::authorize(j.plan.as_ref(), Some(launch))?;
        let review = Review::journal(j, self.material.contract())?;
        let terminal = Terminal::journal(j, &review)?;
        let mut next = j.clone();
        let work = next.synthesis.as_mut().ok_or_else(invalid)?.begin(
            terminal,
            random_id(&self.db)?,
            owner,
            now_ms()?,
        )?;
        self.commit_synthesis(next)?;
        Ok(work)
    }

    pub fn complete_synthesis(
        &mut self,
        request: &Attempt,
        elapsed: Duration,
        delivery: Option<crate::experiment::investigation::research::Delivery>,
        status: Status,
        observation: worker::Observation,
        disposition: Disposition,
    ) -> Result<(), Error> {
        self.verify_owner()?;
        let mut next = self.journal.clone();
        let pending = next
            .synthesis
            .as_mut()
            .and_then(|s| s.pending_mut())
            .filter(|a| {
                a.id == request.id && a.owner == request.owner && a.request_id == request.request_id
            })
            .ok_or_else(invalid)?;
        let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);

        // A cancellation can race the handoff after collection succeeded.
        // Keep the actual process status and any usage, even on that path.
        let disposition = if next.managed == Some(Managed::Cancelled) {
            Disposition::Cancelled
        } else {
            disposition
        };

        pending.completion = Some(Completion::new(
            pending,
            elapsed_ms,
            now_ms()?,
            delivery,
            status,
            observation,
            disposition,
        )?);
        self.commit_synthesis(next)
    }

    fn commit_synthesis(&mut self, next: Journal) -> Result<(), Error> {
        Review::journal(&next, self.material.contract())?;
        self.commit(next)
    }
}

fn invalid() -> Error {
    Error::Invalid("unauthorized, stale or duplicate synthesis transition".into())
}
