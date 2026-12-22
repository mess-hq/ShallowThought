//! Save the request before launch. A settled reply and its derived choice
//! replace that intent in one compare-and-swap, including after a pause.

use std::time::Duration;

use super::{Error, Journal, Managed, Review, Status, Store, now_ms, random_id, worker};
use crate::experiment::investigation::{
    Finding,
    research::{Attempt, Completion, Context, Disposition},
};

impl Journal {
    // Before the first turn a resume delegates the initial conditional plan.
    // Later a committed choice permits just its local pair without a new grant.
    pub fn needs_research_grant(&self, finding: Option<&Finding>) -> bool {
        self.investigation().is_some_and(|s| s.research.is_some())
            && (self.research_attempts().is_empty()
                || finding.is_some_and(|f| f.pending_research.is_some()))
    }

    pub fn research_context(&self, index: usize) -> Result<Context<'_>, Error> {
        Context::at(
            &self.run_id,
            self.approved_plan_id
                .as_deref()
                .ok_or(Error::PlanApproval)?,
            self.deadline_ms,
            self.research_attempts(),
            index,
            |step| {
                self.completed
                    .iter()
                    .find(|c| c.intent.step == step)
                    .map(|c| c.intent.id.as_str())
            },
        )
    }
}

impl Store {
    pub fn begin_research(
        &mut self,
        owner: &str,
        launch: &worker::Launch,
    ) -> Result<Attempt, Error> {
        self.verify_owner()?;
        let j = &self.journal;
        let contract = self.material.contract();
        let review = Review::journal(j, contract)?;
        let denied = || Error::Invalid("research turn not authorized".into());

        if !review.needs_research()
            || j.managed != Some(Managed::Open)
            || j.approved_plan_id != j.plan_id()
            || j.outstanding()
            || j.closed.is_some()
            || j.publication.is_some()
        {
            return Err(denied());
        }

        worker::authorize(j.plan.as_ref(), Some(launch))?;
        let finding = review.finding().ok_or_else(denied)?;
        let spec = j.investigation().ok_or_else(denied)?;
        let started = now_ms()?;
        let attempt = Attempt::new(
            j.research_context(j.research_attempts().len())?,
            spec,
            contract,
            finding,
            random_id(&self.db)?,
            owner,
            started,
        )?;
        let mut next = j.clone();

        if spec.challenges() {
            next.turns.push(attempt.clone());
        } else {
            next.research = Some(Box::new(attempt.clone()));
        }

        next.verify_schedule(None)?;
        Review::journal(&next, contract)?;
        self.commit_research(next)?;
        Ok(attempt)
    }

    pub fn complete_research(
        &mut self,
        request: &Attempt,
        elapsed: Duration,
        status: Status,
        observation: worker::Observation,
        disposition: Disposition,
    ) -> Result<(), Error> {
        self.verify_owner()?;
        let mut next = self.journal.clone();
        let attempt = next
            .research
            .as_deref_mut()
            .or_else(|| next.turns.last_mut())
            .filter(|a| {
                a.id == request.id
                    && a.owner == request.owner
                    && a.request_id == request.request_id
                    && a.completion.is_none()
            })
            .ok_or_else(|| Error::Invalid("stale or duplicate research completion".into()))?;
        let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        let finished = now_ms()?;

        let disposition = if next.managed == Some(Managed::Cancelled) || status == Status::Cancelled
        {
            Disposition::Cancelled
        } else if finished >= next.deadline_ms
            || attempt.started_unix_ms.saturating_add(elapsed_ms) >= next.deadline_ms
            || status == Status::Timeout
        {
            Disposition::Expired
        } else {
            disposition
        };

        attempt.completion = Some(Completion::new(
            attempt,
            elapsed_ms,
            finished,
            status,
            observation,
            disposition,
        )?);
        let finding = Review::choices(&next, self.material.contract())?;

        if !finding.decisions.starts_with(&next.decisions) {
            return Err(Error::Invalid("earlier research decisions changed".into()));
        }

        next.selection = finding.selection;
        next.decisions = finding.decisions;
        self.commit_research(next)
    }

    fn commit_research(&mut self, next: Journal) -> Result<(), Error> {
        let checksum = Self::update(&self.db, &next, &self.checksum)?;
        self.checksum = checksum;
        self.journal = next;
        Ok(())
    }
}
