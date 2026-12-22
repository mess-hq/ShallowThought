//! Save the request before launch. A settled reply and its derived choice
//! replace that intent in one compare-and-swap, including after a pause.

use std::time::Duration;

use super::{Error, Journal, Managed, Review, Status, Step, Store, now_ms, random_id, worker};
use crate::experiment::investigation::research::{Attempt, Completion, Context, Disposition};

impl Journal {
    pub fn research_context(&self) -> Result<Context<'_>, Error> {
        let parent = self
            .completed
            .iter()
            .find(|c| c.intent.step == Step::Candidate)
            .ok_or_else(|| Error::Invalid("missing research parent attempt".into()))?;
        Ok(Context {
            run_id: &self.run_id,
            plan_id: self
                .approved_plan_id
                .as_deref()
                .ok_or(Error::PlanApproval)?,
            deadline_ms: self.deadline_ms,
            parent_attempt_id: &parent.intent.id,
        })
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
            || j.research.is_some()
            || j.outstanding()
            || j.closed.is_some()
            || j.publication.is_some()
        {
            return Err(denied());
        }

        worker::authorize(j.plan.as_ref(), Some(launch))?;
        let first = review
            .finding()
            .and_then(|f| f.observations.first())
            .ok_or_else(denied)?;
        let started = now_ms()?;
        let attempt = Attempt::new(
            j.research_context()?,
            j.investigation().ok_or_else(denied)?,
            contract,
            first,
            random_id(&self.db)?,
            owner,
            started,
        )?;
        let mut next = j.clone();
        next.research = Some(Box::new(attempt.clone()));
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
        next.selection = Review::choose(&next, self.material.contract())?;
        self.commit_research(next)
    }

    fn commit_research(&mut self, next: Journal) -> Result<(), Error> {
        let checksum = Self::update(&self.db, &next, &self.checksum)?;
        self.checksum = checksum;
        self.journal = next;
        Ok(())
    }
}
