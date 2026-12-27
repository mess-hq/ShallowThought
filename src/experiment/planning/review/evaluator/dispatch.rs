//! Run one preparation on its owner. A write transaction rechecks approval
//! and records possible delivery. A withdrawal that commits first sends
//! nothing. Peer cleanup can still veto a launch after that transaction.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use super::{
    super::{Error, invalid},
    Record, Submission,
    contract::Request,
    journal::Journal,
    record::{Timing, damaged},
};
use crate::experiment::{
    definition::agents::DraftSettings,
    planning::{Launches, record::Stop, settings::Binding},
    process::{BUDGET, Status},
    service::HomeLock,
    store::now_ms,
    worker::{Launch, ReadOnlyReply, ReadOnlyWorkspace},
};

/// How soon a running call learns that its approval ended.
const WATCH: Duration = Duration::from_secs(1);

struct State {
    journal: Journal,
    watched: Instant,
    #[cfg(test)]
    after_rewind: Option<Box<dyn FnOnce() + Send>>,
}

pub(in crate::experiment::planning) struct Job {
    pub draft: String,
    state: Mutex<State>,
    uncertain: AtomicBool,
    cancel: AtomicBool,
    deadline: Instant,
    until: u64,
    binding: Binding,
    requests: Vec<Request>,
    parallel: bool,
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
        let mut requests = vec![request];
        let mut parallel = false;

        if let Some(terms) = &job.inputs.generated
            && terms.second.is_some()
        {
            let second = requests[0].clone().controls()?;
            journal.record.verify_at(1, &second)?;
            requests.push(second);
            parallel = terms.parallel == 2;
        }

        Ok(Self {
            draft: binding.draft.clone(),
            deadline: start + Duration::from_secs(binding.approved.seconds),
            until: journal.record.deadline_ms,
            state: Mutex::new(State {
                journal,
                watched: start,
                #[cfg(test)]
                after_rewind: None,
            }),
            uncertain: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            binding,
            requests,
            parallel,
            launch: job.launch,
            path: OsString::from_vec(job.path),
        })
    }

    pub fn cancel(&self) -> Result<(), Error> {
        let mut state = self.lock()?;
        state
            .journal
            .update(|record, _, _| record.cancel())
            .inspect_err(|_| self.uncertain.store(true, Ordering::Release))?;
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

        if self.parallel {
            thread::scope(|scope| {
                let other = thread::Builder::new()
                    .name("checks-author".into())
                    .spawn_scoped(scope, || self.work())?;
                let here = self.work();
                let there = other
                    .join()
                    .map_err(|_| invalid("an author was interrupted"))?;
                here.and(there)
            })?;
        } else {
            for _ in &self.requests {
                self.work()?;
            }
        }

        // A failed post-login checkpoint can still yield a recorded
        // launch failure. The owner must reconcile any unsent reservation
        // before it forgets the job, even if every collection returned.
        if self.lock()?.journal.record.held() {
            return Err(invalid("evaluator preparation needs reconciliation"));
        }

        Ok(())
    }

    fn work(&self) -> Result<(), Error> {
        let mut state = self.lock()?;
        let Some(index) = state.journal.record.next() else {
            return Ok(());
        };
        let request = self.requests.get(index).ok_or_else(damaged)?;

        let settings = &self.binding.approved;

        let (launch, runtime) = if index == 0 {
            (self.launch.primary.as_ref(), &settings.runtime)
        } else {
            let recipient = settings.reviewer.as_ref().ok_or_else(damaged)?;
            (self.launch.reviewer()?, &recipient.runtime)
        };

        // Launching a provider without a login check already sends the
        // prompt, so its attempt and its dispatch are one step.
        if !self.pass(&mut state, index, |record, now| record.begin_at(index, now))? {
            return Ok(());
        }

        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-intent");

        // The lock orders cancellation with spawn. Peer cleanup loss is
        // published without it, even while the worker stages the prompt.
        let started = Instant::now();
        let workspace = self.workspace(launch, request.schema);
        #[cfg(test)]
        let workspace = workspace.map(|mut w| {
            w.after_rewind = state.after_rewind.take();
            w
        });
        let child = workspace.and_then(|w| {
            w.start_guarded(request, || {
                // A validation grant can lose its approval or selected recipient
                // while the serialized prompt is being staged.
                if request.role == super::contract::Assignment::ControlReviewer
                    && !self
                        .pass(&mut state, index, |_, _| Ok(()))
                        .map_err(unavailable)?
                {
                    return Err(Status::Cancelled);
                }

                self.check_cleanup()
            })
        });
        drop(state);

        let model = runtime.live().map_or("unknown", |live| live.model);
        let reply = ReadOnlyReply::collect(child, model, launch, || self.send(index));
        self.settle(index, started, reply)
    }

    fn settle(
        &self,
        index: usize,
        started: Instant,
        reply: Result<ReadOnlyReply, Error>,
    ) -> Result<(), Error> {
        // A peer can hold the mutex through commit and input staging.
        // Publish cleanup loss before trying to take that mutex.
        if reply.is_err() {
            self.uncertain.store(true, Ordering::Release);
        }

        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-replied");

        let mut state = self.lock()?;
        let reply = reply.inspect_err(|_| self.lost(&state, index))?;
        let request = self.requests.get(index).ok_or_else(damaged)?;
        state
            .journal
            .update(|record, db, loss| {
                self.check_assignments(record, db);

                // Waiting for the writer and replaying the approval both use
                // the same budget as the calls. Only now can the reply count.
                let timing = Timing {
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    now: now_ms()?,
                    // Completion also checks wall time against its saved deadline.
                    expired: Instant::now() >= self.deadline,
                };
                record.complete_at(index, request, reply, timing, loss)
            })
            .inspect_err(|_| self.lost(&state, index))?;

        if state.journal.record.stop.is_some() {
            self.cancel.store(true, Ordering::Release);
        }

        Ok(())
    }

    // Close both disclosure gates before releasing the mutex on an
    // uncertain transition. Stop even a stalled login, but let a sibling
    // whose prompt already left return its own receipt.
    fn lost(&self, state: &State, index: usize) {
        self.uncertain.store(true, Ordering::Release);
        let record = &state.journal.record;

        let peer = if index == 0 {
            record.second()
        } else {
            record.attempt.as_ref()
        };

        if peer.is_none_or(|attempt| attempt.sent_ms.is_none()) {
            self.cancel.store(true, Ordering::Release);
        }
    }

    // The login check can outlive the approval, the settings or the client.
    fn send(&self, index: usize) -> Result<MutexGuard<'_, State>, Status> {
        #[cfg(test)]
        crate::experiment::tests::checkpoint("evaluator-login");

        let mut state = self.lock().map_err(unavailable)?;

        if self
            .pass(&mut state, index, |record, now| record.sent(index, now))
            .map_err(unavailable)?
        {
            self.check_cleanup()?;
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
        index: usize,
        step: impl FnOnce(&mut super::Record, u64) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        if state.journal.record.stop.is_some() || self.cancel.load(Ordering::Acquire) {
            return Ok(false);
        }

        let open = state
            .journal
            .update(|record, db, loss| {
                if let Some(reason) = loss {
                    record.retire(reason, now_ms()?)?;
                    return Ok(false);
                }

                record.verify_at(index, self.requests.get(index).ok_or_else(damaged)?)?;

                if record.version < 3 {
                    self.binding.check(db, &self.launch, &self.path)?;
                } else if !self.check_assignments(record, db) {
                    return Ok(false);
                }

                let now = now_ms()?;

                if Instant::now() >= self.deadline || now >= record.deadline_ms {
                    record.stop = Some(Stop::Expired);
                    return Ok(false);
                }

                if self.uncertain.load(Ordering::Acquire) {
                    return Ok(false);
                }

                step(record, now).map(|()| true)
            })
            .inspect_err(|_| self.lost(state, index))?;

        if !open {
            self.cancel.store(true, Ordering::Release);
        }

        Ok(open)
    }

    // A profile edit can also lower the allowed parallelism. Close the
    // reservation in the same transaction, even before the first launch.
    fn check_assignments(&self, record: &mut Record, db: &Connection) -> bool {
        let Some(terms) = &record.inputs.generated else {
            return true;
        };
        let binding = &self.binding;
        let valid = DraftSettings::load(&binding.home, db, &binding.draft).is_ok_and(|assigned| {
            terms.unchanged(&binding.approved, &assigned)
                && record
                    .inputs
                    .settings_for(&assigned, &self.launch, &self.path)
                    .is_ok_and(|s| s == binding.approved)
        });

        if !valid {
            record.stop = record.stop.or(Some(Stop::Cancelled));

            if let Some(products) = &mut record.products {
                products.settings_changed = true;
            }
        }

        valid
    }

    fn workspace(&self, launch: &Launch, schema: &str) -> Result<ReadOnlyWorkspace<'_>, Status> {
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(self.until.saturating_sub(now));
        let end = self.deadline.min(Instant::now() + left.min(BUDGET));
        let workspace = ReadOnlyWorkspace::prepare(launch, &self.path, &self.cancel, end, schema)?;
        self.check_cleanup()?;
        Ok(workspace)
    }

    // COMMIT can wait on a reader and staging can wait on I/O. Recheck
    // after each. A saved launch failure overrides the delivery marker.
    fn check_cleanup(&self) -> Result<(), Status> {
        if self.uncertain.load(Ordering::Acquire) {
            return Err(Status::Cancelled);
        }

        Ok(())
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

#[cfg(test)]
mod tests;
