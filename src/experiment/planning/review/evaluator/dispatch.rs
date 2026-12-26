//! Run one preparation on its owner. The last step before a prompt can
//! leave is a write transaction that derives the approval again and saves
//! that the prompt may have left. A withdrawal that commits first sends
//! nothing. One that commits later cannot recall what may have been sent.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use super::{
    super::{Error, invalid},
    Submission,
    contract::{Request, SCHEMA},
    journal::Journal,
    record::Timing,
};
use crate::experiment::{
    planning::{Launches, record::Stop, settings::Binding},
    process::{BUDGET, Status},
    service::HomeLock,
    store::now_ms,
    worker::{ReadOnlyReply, ReadOnlyWorkspace},
};

/// How soon a running call learns that its approval ended.
const WATCH: Duration = Duration::from_secs(1);

struct State {
    journal: Journal,
    watched: Instant,
}

pub(in crate::experiment::planning) struct Job {
    pub draft: String,
    state: Mutex<State>,
    cancel: AtomicBool,
    deadline: Instant,
    until: u64,
    binding: Binding,
    request: Request,
    launch: Launches,
    path: OsString,
}

impl Job {
    /// Admission saves the intent and starts no process.
    pub fn admit(
        lock: &HomeLock,
        job: Submission,
        owner: &str,
        build: &str,
        start: Instant,
    ) -> Result<Self, Error> {
        let binding = job.binding(lock.dir());
        let (journal, request) = Journal::admit(lock.dir(), &job, owner, build)?;
        Ok(Self {
            draft: binding.draft.clone(),
            deadline: start + Duration::from_secs(binding.approved.seconds),
            until: journal.record.deadline_ms,
            state: Mutex::new(State {
                journal,
                watched: start,
            }),
            cancel: AtomicBool::new(false),
            binding,
            request,
            launch: job.launch,
            path: OsString::from_vec(job.path),
        })
    }

    pub fn cancel(&self) -> Result<(), Error> {
        let mut state = self.lock()?;
        state.journal.update(|record, _, _| record.cancel())?;
        self.cancel.store(true, Ordering::Release);
        Ok(())
    }

    /// A withdrawal or an edit is saved by another process, which may be
    /// gone already. Look for one while the call runs and stop the work. A
    /// read that fails is repeated. Sending and settling check regardless.
    pub fn watch(&self) {
        // Leave the checks around sending and settling on their own.
        #[cfg(test)]
        if std::env::var_os("THO_TEST_UNWATCHED").is_some() {
            return;
        }

        let Ok(mut state) = self.state.try_lock() else {
            return;
        };

        if state.watched.elapsed() < WATCH {
            return;
        }

        state.watched = Instant::now();
        let record = &state.journal.record;

        if !record.held() || record.retired.is_some() {
            return;
        }

        let Ok(Some(reason)) = state.journal.observe_loss() else {
            return;
        };

        // The loss is already on disk. Stop even if this checkpoint fails.
        // Settlement independently rechecks the approval and history.
        self.cancel.store(true, Ordering::Release);
        let _ = state
            .journal
            .update(|record, _, _| record.retire(reason, now_ms()?));
    }

    pub fn run(&self) -> Result<(), Error> {
        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-admitted");

        let mut state = self.lock()?;

        // Launching a provider without a login check already sends the
        // prompt, so its attempt and its dispatch are one step.
        if !self.pass(&mut state, |record, now| record.begin(now))? {
            return Ok(());
        }

        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-intent");

        // Hold the lock across the spawn. No cancellation can then fall
        // between the saved intent and the process it describes.
        let started = Instant::now();
        let launch = &self.launch.primary;
        let child = self.workspace().and_then(|w| w.start(&self.request));
        drop(state);

        let model = self
            .binding
            .approved
            .runtime
            .live()
            .map_or("unknown", |live| live.model);
        // A collection error leaves the intent open for a person. Nothing
        // here may repeat it.
        let reply = ReadOnlyReply::collect(child, model, launch, || self.send())?;

        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-replied");

        let mut state = self.lock()?;
        let timing = Timing {
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            now: now_ms()?,
            expired: self.expired()?,
        };
        state
            .journal
            .update(|record, _, loss| record.complete(&self.request, reply, timing, loss))
    }

    // The login check can outlive the approval, the settings or the client.
    fn send(&self) -> Result<MutexGuard<'_, State>, Status> {
        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-login");

        let mut state = self.lock().map_err(unavailable)?;

        if self.cancel.load(Ordering::Acquire) {
            return Err(Status::Cancelled);
        }

        if self
            .pass(&mut state, |record, now| record.sent(now))
            .map_err(unavailable)?
        {
            return Ok(state);
        }

        Err(if state.journal.record.stop == Some(Stop::Expired) {
            Status::Timeout
        } else {
            Status::Cancelled
        })
    }

    /// The gate before every step that can disclose or spend. Taking the
    /// step and finding that it may still be taken are one transaction.
    fn pass(
        &self,
        state: &mut State,
        step: impl FnOnce(&mut super::Record, u64) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        if state.journal.record.stop.is_some() {
            return Ok(false);
        }

        let expired = self.expired()?;
        let open = state.journal.update(|record, db, loss| {
            let now = now_ms()?;

            if let Some(reason) = loss {
                record.retire(reason, now)?;
                return Ok(false);
            }

            if expired || now >= record.deadline_ms {
                record.stop = Some(Stop::Expired);
                return Ok(false);
            }

            record.verify_request(&self.request)?;
            self.binding.check(db, &self.launch, &self.path)?;
            step(record, now).map(|()| true)
        })?;

        if !open {
            self.cancel.store(true, Ordering::Release);
        }

        Ok(open)
    }

    fn workspace(&self) -> Result<ReadOnlyWorkspace<'_>, Status> {
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(self.until.saturating_sub(now));
        let end = self.deadline.min(Instant::now() + left.min(BUDGET));
        Ok(ReadOnlyWorkspace::prepare(
            &self.launch.primary,
            &self.path,
            &self.cancel,
            end,
            SCHEMA,
        )?)
    }

    fn expired(&self) -> Result<bool, Error> {
        Ok(Instant::now() >= self.deadline || now_ms()? >= self.until)
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state
            .lock()
            .map_err(|_| invalid("evaluator owner failed"))
    }
}

fn unavailable(_: Error) -> Status {
    Status::Io("worker I/O failed".into())
}
