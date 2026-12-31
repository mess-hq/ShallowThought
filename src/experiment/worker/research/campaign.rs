//! A research turn and an optional brief spend the same named grant.
//! Keep the durable intent across both phases of a checked invocation.

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{Error, FailureKind, Reply, Status, Store, Workspace, recovery};
use crate::experiment::{
    definition::ResearchGrant,
    investigation::{
        research::{self, Delivery, Disposition},
        synthesis,
    },
    service::HomeLock,
    store::{Managed, now_ms},
};

enum Turn<'a> {
    Research(&'a research::Attempt),
    Synthesis(&'a synthesis::Attempt, &'a synthesis::Request),
}

impl Turn<'_> {
    fn pending(&self, store: &Store, owner: &str) -> bool {
        let j = &store.journal;

        match self {
            Self::Research(expected) => j.pending_research().is_some_and(|a| {
                a.owner == owner
                    && a.id == expected.id
                    && a.request_id == expected.request_id
                    && a.request == expected.request
                    && j.pending_synthesis().is_none()
            }),
            Self::Synthesis(expected, request) => j.pending_synthesis().is_some_and(|a| {
                a.owner == owner
                    && a.id == expected.id
                    && a.request_id == expected.request_id
                    && a.deadline_unix_ms == expected.deadline_unix_ms
                    && a.matches(request)
                    && j.pending_research().is_none()
            }),
        }
    }

    fn deadline(&self, store: &Store) -> u64 {
        match self {
            Self::Research(_) => store.journal.deadline_ms,
            Self::Synthesis(a, _) => store.journal.deadline_ms.min(a.deadline_unix_ms),
        }
    }
}

pub(in crate::experiment) struct ReadOnlyWorker<'a> {
    pub store: &'a Mutex<Store>,
    pub owner: &'a str,
    pub home: &'a HomeLock,
    pub grant: &'a ResearchGrant,
    pub path: &'a OsStr,
    pub cancel: &'a AtomicBool,
    pub deadline: Instant,
}

impl ReadOnlyWorker<'_> {
    pub fn research(&self, mut guard: MutexGuard<'_, Store>) -> Result<(), Error> {
        let policy = guard
            .journal
            .plan
            .as_ref()
            .and_then(|p| p.effective.research())
            .ok_or_else(|| Error::Invalid("missing research policy".into()))?;
        let model = policy
            .runtime
            .live()
            .ok_or_else(|| Error::Invalid("missing research runtime".into()))?
            .model
            .to_owned();

        // Older policies stage before admission. An adaptive attempt
        // spends its role allowance even if staging subsequently fails.
        let staged = if policy.adaptive() {
            None
        } else {
            Some(
                self.prepare(self.deadline, policy.terms().schema)
                    .map_err(|_| Error::Invalid("research workspace unavailable".into()))?,
            )
        };

        let attempt = guard.begin_research(self.owner, &self.grant.approved)?;
        let started = Instant::now();
        #[cfg(test)]
        {
            crate::experiment::tests::checkpoint("research-intent");
            crate::experiment::tests::checkpoint(&format!(
                "research-intent-{}",
                guard.journal.research_attempts().len()
            ));
        }

        let (reply, delivery) = self.dispatch(
            guard,
            Turn::Research(&attempt),
            staged
                .map(Ok)
                .unwrap_or_else(|| self.prepare(self.deadline, attempt.request.schema())),
            &model,
            self.deadline,
        )?;
        let disposition = reply.message.map_or_else(Disposition::Failed, |text| {
            Disposition::check(text, &attempt.request)
        });

        #[cfg(test)]
        {
            crate::experiment::tests::checkpoint("research-handoff");
            let count = recovery::lock(self.store)?
                .journal
                .research_attempts()
                .len();
            crate::experiment::tests::checkpoint(&format!("research-handoff-{count}"));
        }

        recovery::lock(self.store)?.complete_research(
            &attempt,
            started.elapsed(),
            delivery,
            reply.status,
            reply.observation,
            disposition,
        )?;
        #[cfg(test)]
        {
            crate::experiment::tests::checkpoint("research-committed");
            let count = recovery::lock(self.store)?
                .journal
                .research_attempts()
                .len();
            crate::experiment::tests::checkpoint(&format!("research-committed-{count}"));
        }

        Ok(())
    }

    pub fn synthesize(&self, mut guard: MutexGuard<'_, Store>) -> Result<(), Error> {
        let (attempt, request) = guard.begin_synthesis(self.owner, &self.grant.approved)?;
        let started = Instant::now();
        let remaining = Duration::from_millis(attempt.deadline_unix_ms.saturating_sub(now_ms()?));
        let end = self
            .deadline
            .min(started + remaining.min(Duration::from_millis(synthesis::MAX_MS)));
        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-intent");

        let (reply, delivery) = self.dispatch(
            guard,
            Turn::Synthesis(&attempt, &request),
            self.prepare(end, synthesis::SCHEMA),
            &attempt.requested_model,
            end,
        )?;
        let disposition = reply
            .message
            .map_or_else(synthesis::Disposition::Failed, |text| {
                synthesis::Disposition::check(text, &request)
            });

        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-handoff");
        recovery::lock(self.store)?.complete_synthesis(
            &attempt,
            started.elapsed(),
            delivery,
            reply.status,
            reply.observation,
            disposition,
        )?;
        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-committed");
        Ok(())
    }

    fn prepare(&self, deadline: Instant, schema: &str) -> Result<Workspace<'_>, Status> {
        // Staging is possible without an installed CLI. Release below
        // requires the pinned absolute command even on the direct path.
        Workspace::prepare(
            self.grant.program().unwrap_or(&self.grant.approved),
            self.path,
            self.cancel,
            deadline,
            schema,
        )
        .map_err(Status::from)
    }

    fn dispatch(
        &self,
        guard: MutexGuard<'_, Store>,
        turn: Turn<'_>,
        workspace: Result<Workspace<'_>, Status>,
        model: &str,
        end: Instant,
    ) -> Result<(Reply, Option<Delivery>), Error> {
        let child = workspace.and_then(|workspace| {
            self.release(&guard, &turn, end).map_err(status)?;
            match turn {
                Turn::Research(a) => workspace.start_guarded(&a.request, || {
                    self.release(&guard, &turn, end).map_err(status)
                }),
                Turn::Synthesis(_, request) => workspace.start(request),
            }
        });
        drop(guard);

        let mut denied = None;
        let reply = Reply::collect(child, model, &self.grant.approved, || {
            #[cfg(test)]
            crate::experiment::tests::checkpoint(match turn {
                Turn::Research(_) => "research-login",
                Turn::Synthesis(..) => "synthesis-login",
            });

            let guard = recovery::lock(self.store).map_err(|_| status(Delivery::Changed))?;
            self.release(&guard, &turn, end).map_err(|cause| {
                denied = Some(cause);
                status(cause)
            })?;
            // Reply::collect drops this guard immediately after spawn.
            Ok(guard)
        })?;

        let delivery = self.grant.checked.then(|| match reply.preflight_confirmed {
            None => Delivery::CheckNotStarted,
            Some(false) => Delivery::LoginUnconfirmed,
            Some(true) if reply.message == Err(FailureKind::Launch) => {
                denied.unwrap_or(Delivery::ModelNotStarted)
            }
            Some(true) => Delivery::ModelStarted,
        });

        Ok((reply, delivery))
    }

    // Recheck, never re-admit. A stale owner cannot settle its intent
    // either, so an unconfirmed launch still blocks reconciliation.
    fn release(&self, store: &Store, turn: &Turn<'_>, end: Instant) -> Result<(), Delivery> {
        let j = &store.journal;

        if !self.home.current()
            || !turn.pending(store, self.owner)
            || j.pending.is_some()
            || j.closed.is_some()
            || j.publication.is_some()
            || j.approved_plan_id != j.plan_id()
            || self
                .grant
                .authorize(j.plan.as_ref(), j.research_binding_sha256.as_deref())
                .is_err()
            || self.grant.program().is_none()
            || !self.grant.current(self.path)
            || store.verify_dispatch().is_err()
        {
            return Err(Delivery::Changed);
        }

        if self.cancel.load(Ordering::Relaxed) || j.managed == Some(Managed::Cancelled) {
            return Err(Delivery::Cancelled);
        }

        if j.managed != Some(Managed::Open) {
            return Err(Delivery::Paused);
        }

        if now_ms().map_err(|_| Delivery::Changed)? >= turn.deadline(store) || Instant::now() >= end
        {
            return Err(Delivery::Expired);
        }

        Ok(())
    }
}

fn status(reason: Delivery) -> Status {
    match reason {
        Delivery::Cancelled => Status::Cancelled,
        Delivery::Expired => Status::Timeout,
        _ => Status::Io("worker I/O failed".into()),
    }
}
