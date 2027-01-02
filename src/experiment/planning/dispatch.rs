//! One execution slot, cancellation path and read-only workspace for both
//! proposal generation and review. The conditional reviewer runs on the
//! same owner thread and the remainder of the original operation deadline.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::review::evaluator::qualification::experiment;

use super::{
    Error, Launches, Need, Submission, invalid,
    inventory::Excerpt,
    journal::Journal,
    record::{self, Stop},
    review::{self, evaluator, perspectives},
    settings::Binding,
};
use crate::experiment::{
    process::Status,
    service::HomeLock,
    store::now_ms,
    worker::{Launch, ReadOnlyReply, ReadOnlyWorkspace},
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Task {
    Propose(Box<Submission>),
    Review(Box<review::Submission>),
    Perspectives(Box<perspectives::Submission>),
    Prepare(Box<evaluator::Submission>),
    Qualify(Box<evaluator::qualification::Confirmation>),
    Experiment(Box<experiment::Confirmation>),
}

impl Task {
    pub(in crate::experiment) fn id(&self) -> &str {
        match self {
            Self::Propose(job) => job.id(),
            Self::Review(job) => job.id(),
            Self::Perspectives(job) => job.id(),
            Self::Prepare(job) => job.id(),
            Self::Qualify(job) => job.id(),
            Self::Experiment(job) => job.id(),
        }
    }
}

pub(in crate::experiment) struct Active {
    pub id: String,
    pub draft: String,
    operation: Operation,
    handle: JoinHandle<Result<(), Error>>,
}

impl Active {
    pub fn start(
        lock: &Arc<HomeLock>,
        task: Task,
        owner: &str,
        build: &str,
    ) -> Result<Self, Error> {
        let start = Instant::now();
        let id = task.id().to_owned();
        let home = lock.dir();

        let (work, binding, launch, path, until) = match task {
            Task::Propose(submission) => {
                let journal = Journal::admit(home, &submission, owner, build)?;
                let deadline = journal.record.deadline_ms;
                let binding = Binding {
                    home: home.into(),
                    draft: submission.inputs.draft_id.clone(),
                    need: Need::Both,
                    approved: submission.inputs.settings(),
                };
                (
                    Work::Propose(Box::new(journal), submission.excerpts),
                    binding,
                    submission.launch,
                    submission.path,
                    deadline,
                )
            }
            Task::Perspectives(submission) => {
                let job = perspectives::Job::admit(lock, *submission, owner, build, start)?;
                let job = Arc::new(job);
                let draft = job.draft.clone();
                let operation = Operation::Round(Arc::clone(&job));
                return Self::own(id, draft, operation, move || job.run());
            }
            Task::Experiment(confirmed) => {
                #[cfg(test)]
                if let Some(active) = Self::rehearse(lock, &confirmed, owner) {
                    return active;
                }

                let job = Arc::new(experiment::Job::admit(lock, *confirmed, owner)?);
                let operation = Operation::Experiment(Arc::clone(&job));
                return Self::own(id, job.draft.clone(), operation, move || job.run());
            }
            Task::Qualify(confirmed) => {
                let job = Arc::new(evaluator::qualification::Job::admit(
                    lock, *confirmed, owner,
                )?);
                let operation = Operation::Qualification(Arc::clone(&job));
                return Self::own(id, job.draft.clone(), operation, move || job.run());
            }
            Task::Prepare(submission) => {
                let job = evaluator::Job::admit(lock, *submission, owner, build, start)?;
                let job = Arc::new(job);
                let draft = job.draft.clone();
                let operation = Operation::Preparation(Arc::clone(&job));
                return Self::own(id, draft, operation, move || job.run());
            }
            Task::Review(submission) => {
                let binding = submission.binding(home);
                let (job, launch, path) = review::Job::admit(home, *submission, owner, build)?;
                let until = job.deadline_ms;
                (Work::Review(Box::new(job)), binding, launch, path, until)
            }
        };

        let draft = binding.draft.clone();
        let seconds = binding.approved.seconds;

        // Neither a wall-clock adjustment nor admission time can extend
        // the operator's ceiling.
        let job = Arc::new(Job {
            work: Mutex::new(work),
            cancel: AtomicBool::new(false),
            deadline: start + Duration::from_secs(seconds),
            until,
            binding,
            launch,
            path: OsString::from_vec(path),
        });
        let operation = Operation::Turns(Arc::clone(&job));
        Self::own(id, draft, operation, move || job.run())
    }

    fn own(
        id: String,
        draft: String,
        operation: Operation,
        run: impl FnOnce() -> Result<(), Error> + Send + 'static,
    ) -> Result<Self, Error> {
        #[cfg(test)]
        if std::env::var_os("THO_TEST_FAIL_PLANNING_START").is_some() {
            return Err(std::io::Error::other("PRIVATE_DIAGNOSTIC at worker startup").into());
        }

        let handle = thread::Builder::new().name("planning".into()).spawn(run)?;
        Ok(Self {
            id,
            draft,
            operation,
            handle,
        })
    }

    #[cfg(test)]
    pub(in crate::experiment::planning) fn simulated_experiment(
        id: String,
        job: Arc<experiment::Job>,
        run: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self::own(
            id,
            job.draft.clone(),
            Operation::Experiment(job),
            move || {
                run();
                Ok(())
            },
        )
        .unwrap()
    }

    /// The worker may still owe cleanup after a committed cancellation.
    /// Only report cancellation while this exact reservation can still be cancelled.
    pub fn experiment_hint(&self, home: &std::path::Path) -> Option<String> {
        if !matches!(self.operation, Operation::Experiment(_)) {
            return None;
        }

        let verified = experiment::active_hint(home, Some((&self.id, &self.draft)));
        Some(verified.unwrap_or_else(|| super::experiment_busy(&self.draft, false)))
    }

    /// Notice an approval that another process retired.
    pub fn watch(&self) {
        match &self.operation {
            Operation::Preparation(job) => job.watch(),
            Operation::Experiment(job) => job.watch(),
            _ => {}
        }
    }

    pub fn cancel(&self, id: &str) -> Result<(), Error> {
        let inactive = || invalid("planning no longer active. Reopen the draft");

        let job = match &self.operation {
            Operation::Turns(job) => job,
            Operation::Round(round) if self.id == id => return round.cancel(),
            Operation::Preparation(job) if self.id == id => return job.cancel(),
            Operation::Qualification(job) if self.id == id => return job.cancel(),
            Operation::Experiment(job) if self.id == id => return job.cancel(),
            Operation::Round(_)
            | Operation::Preparation(_)
            | Operation::Qualification(_)
            | Operation::Experiment(_) => {
                return Err(inactive());
            }
        };

        let mut work = job.lock()?;

        // A new client sees the review turn ID. The original client
        // may still be cancelling the whole operation.
        if self.id != id && !matches!(&*work, Work::Review(turn) if turn.id == id) {
            return Err(inactive());
        }

        match &mut *work {
            Work::Propose(journal, _) => {
                if !journal.record.held() {
                    return Err(invalid("planning already settled. Reopen the draft"));
                }

                journal.record.stop = Some(Stop::Cancelled);
                journal.save()?;
            }
            Work::Review(turn) => turn.cancel()?,
            Work::Between(_) => {}
        }

        job.cancel.store(true, Ordering::Release);
        Ok(())
    }

    pub fn finished(&self) -> bool {
        self.handle.is_finished()
    }

    pub fn join(self) -> Result<(), Error> {
        self.handle
            .join()
            .map_err(|_| invalid("planning was interrupted"))?
    }
}

/// A chain of dependent calls, or independent agents side by side.
enum Operation {
    Turns(Arc<Job>),
    Round(Arc<perspectives::Job>),
    /// One evaluator preparation under a single grant and deadline.
    Preparation(Arc<evaluator::Job>),
    Qualification(Arc<evaluator::qualification::Job>),
    Experiment(Arc<experiment::Job>),
}

enum Work {
    Propose(Box<Journal>, Vec<Excerpt>),
    Review(Box<review::Job>),
    Between(review::Continuation),
}

#[cfg(test)]
impl Work {
    fn checkpoint(&self) -> Option<&'static str> {
        match self {
            Self::Propose(journal, _)
                if journal
                    .record
                    .attempts
                    .last()
                    .is_some_and(|a| a.request.role == super::contract::Role::Select) =>
            {
                Some("planning-selected")
            }
            Self::Between(_) => Some("methodology-candidate"),
            _ => None,
        }
    }
}

struct Job {
    work: Mutex<Work>,
    cancel: AtomicBool,
    deadline: Instant,
    until: u64,
    binding: Binding,
    launch: Launches,
    path: OsString,
}

impl Job {
    fn lock(&self) -> Result<MutexGuard<'_, Work>, Error> {
        self.work
            .lock()
            .map_err(|_| invalid("planning owner failed"))
    }

    fn run(&self) -> Result<(), Error> {
        loop {
            let mut work = self.lock()?;

            let (id, model, started, child, launch) = match &mut *work {
                Work::Propose(journal, _) => {
                    let Some(role) = journal.record.next() else {
                        return Ok(());
                    };

                    if self.expired()? {
                        journal.record.stop = Some(Stop::Expired);
                        return journal.save();
                    }

                    journal.record.begin(role, now_ms()?)?;
                    journal.save()?;
                    #[cfg(test)]
                    crate::experiment::tests::checkpoint("planning-intent");
                    let attempt = journal.record.attempts.last().ok_or_else(record::damaged)?;
                    let model = journal.record.inputs.model().to_owned();
                    let started = Instant::now();
                    let launch = self.launch.primary.as_ref();
                    let child = self
                        .workspace(launch, role.schema())
                        .and_then(|w| w.start(&attempt.request));
                    (attempt.id.clone(), model, started, child, launch)
                }
                Work::Review(job) => {
                    let request = job.request.take().ok_or_else(review::damaged)?;
                    let started = Instant::now();

                    #[cfg(test)]
                    if request.role == review::Role::Methodology {
                        crate::experiment::tests::checkpoint("methodology-intent");
                    }

                    let launch = if job.conditional {
                        self.launch.reviewer()?
                    } else {
                        self.launch.primary.as_ref()
                    };

                    let child = self
                        .workspace(launch, request.role.schema())
                        .and_then(|w| w.start(&request));
                    (job.id.clone(), job.model.clone(), started, child, launch)
                }
                Work::Between(next) => {
                    let Some(job) = next.admit(
                        self.launch.reviewer()?,
                        &self.path,
                        self.cancel.load(Ordering::Acquire),
                        self.expired()?,
                    )?
                    else {
                        return Ok(());
                    };
                    *work = Work::Review(Box::new(job));
                    continue;
                }
            };

            drop(work);
            // A collection error leaves the intent outstanding. Neither the
            // original owner nor a successor may repeat it speculatively.
            let reply = ReadOnlyReply::collect(child, &model, launch, || {
                // A login check can outlive the terminal. Serialize the actual
                // send with cancellation and recheck before giving up stdin.
                let guard = self.lock().map_err(unavailable)?;
                self.ready()?;
                Ok(guard)
            })?;
            let mut work = self.lock()?;
            let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

            self.settle(&mut work, &id, reply, elapsed)?;

            #[cfg(test)]
            let checkpoint = work.checkpoint();
            let settled = matches!(&*work, Work::Review(_));
            drop(work);

            if settled {
                return Ok(());
            }

            #[cfg(test)]
            if let Some(name) = checkpoint {
                crate::experiment::tests::checkpoint(name);
            }
        }
    }

    fn settle(
        &self,
        work: &mut Work,
        id: &str,
        reply: ReadOnlyReply,
        elapsed: u64,
    ) -> Result<(), Error> {
        let next = match work {
            Work::Review(job) => {
                job.finish(reply, elapsed, now_ms()?, Instant::now() >= self.deadline)?
            }
            Work::Propose(journal, eligible) => {
                if journal.record.stop.is_none() && self.expired()? {
                    journal.record.stop = Some(Stop::Expired);
                }

                journal
                    .record
                    .complete(id, reply, elapsed, now_ms()?, eligible)?;
                journal.save()?;
                journal.continuation()
            }
            Work::Between(_) => return Err(review::damaged()),
        };

        if let Some(next) = next {
            *work = Work::Between(next);
        }

        Ok(())
    }

    fn ready(&self) -> Result<(), Status> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(Status::Cancelled);
        }

        self.binding
            .recheck(&self.launch, &self.path)
            .map_err(unavailable)?;

        if self.expired().map_err(unavailable)? {
            return Err(Status::Timeout);
        }

        Ok(())
    }

    fn workspace(&self, launch: &Launch, schema: &str) -> Result<ReadOnlyWorkspace<'_>, Status> {
        self.ready()?;
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(self.until.saturating_sub(now));
        let end = self
            .deadline
            .min(Instant::now() + left.min(super::process::BUDGET));

        Ok(ReadOnlyWorkspace::prepare(
            launch,
            &self.path,
            &self.cancel,
            end,
            schema,
        )?)
    }

    fn expired(&self) -> Result<bool, Error> {
        Ok(Instant::now() >= self.deadline || now_ms()? >= self.until)
    }
}

fn unavailable(_: Error) -> Status {
    Status::Io("worker I/O failed".into())
}
