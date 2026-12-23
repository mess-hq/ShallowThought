//! One execution slot, cancellation path and read-only workspace for both
//! proposal generation and review. A grant never crosses between them.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{
    Error, Submission, invalid,
    inventory::Excerpt,
    journal::Journal,
    record::{self, Stop},
    review,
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
}

impl Task {
    pub(in crate::experiment) fn id(&self) -> &str {
        match self {
            Self::Propose(job) => job.id(),
            Self::Review(job) => job.id(),
        }
    }
}

pub(in crate::experiment) struct Active {
    pub id: String,
    pub draft: String,
    job: Arc<Job>,
    handle: JoinHandle<Result<(), Error>>,
}

impl Active {
    pub fn start(lock: &HomeLock, task: Task, owner: &str, build: &str) -> Result<Self, Error> {
        let start = Instant::now();
        let id = task.id().to_owned();
        let home = lock.dir();

        let (work, launch, path) = match task {
            Task::Propose(submission) => {
                let journal = Journal::admit(home, &submission, owner, build)?;
                (
                    Work::Propose(Box::new(journal), submission.excerpts),
                    submission.launch,
                    submission.path,
                )
            }
            Task::Review(submission) => {
                let (job, launch, path) = review::Job::admit(home, *submission, owner, build)?;
                (Work::Review(Box::new(job)), launch, path)
            }
        };

        let (draft, seconds, until) = match &work {
            Work::Propose(journal, _) => {
                let record = &journal.record;
                (
                    record.inputs.draft_id.clone(),
                    record.inputs.seconds,
                    record.deadline_ms,
                )
            }
            Work::Review(job) => (job.draft.clone(), job.seconds, job.deadline_ms),
        };

        // Neither a wall-clock adjustment nor admission time can extend
        // the operator's ceiling.
        let job = Arc::new(Job {
            work: Mutex::new(work),
            cancel: AtomicBool::new(false),
            start,
            deadline: start + Duration::from_secs(seconds),
            until,
            launch,
            path: OsString::from_vec(path),
        });
        let worker = Arc::clone(&job);
        let handle = thread::Builder::new()
            .name("planning".into())
            .spawn(move || worker.run())?;
        Ok(Self {
            id,
            draft,
            job,
            handle,
        })
    }

    pub fn cancel(&self) -> Result<(), Error> {
        let mut work = self.job.lock()?;

        match &mut *work {
            Work::Propose(journal, _) => {
                if !journal.record.held() {
                    return Err(invalid("planning already settled. Reopen the draft"));
                }

                journal.record.stop = Some(Stop::Cancelled);
                journal.save()?;
            }
            Work::Review(job) => job.cancel()?,
        }

        self.job.cancel.store(true, Ordering::Release);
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

enum Work {
    Propose(Box<Journal>, Vec<Excerpt>),
    Review(Box<review::Job>),
}

struct Job {
    work: Mutex<Work>,
    cancel: AtomicBool,
    start: Instant,
    deadline: Instant,
    until: u64,
    launch: Box<Launch>,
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

            let (id, model, started, child) = match &mut *work {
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
                    let child = self
                        .workspace(role.schema())
                        .and_then(|w| w.start(&attempt.request));
                    (attempt.id.clone(), model, started, child)
                }
                Work::Review(job) => {
                    // The one intent was committed with admission.
                    let request = job.request.take().ok_or_else(review::damaged)?;
                    let child = self
                        .workspace(request.role.schema())
                        .and_then(|w| w.start(&request));
                    (job.id.clone(), job.model.clone(), self.start, child)
                }
            };

            drop(work);
            // A collection error leaves the intent outstanding. Neither the
            // original owner nor a successor may repeat it speculatively.
            let reply = ReadOnlyReply::collect(child, &model)?;
            let mut work = self.lock()?;
            let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

            match &mut *work {
                Work::Review(job) => return job.finish(reply, elapsed, now_ms()?),
                Work::Propose(journal, eligible) => {
                    if journal.record.stop.is_none() && self.expired()? {
                        journal.record.stop = Some(Stop::Expired);
                    }

                    journal
                        .record
                        .complete(&id, reply, elapsed, now_ms()?, eligible)?;
                    journal.save()?;
                }
            }

            #[cfg(test)]
            let selected = matches!(&*work, Work::Propose(journal, _) if journal.record.attempts.last().is_some_and(|a| a.request.role == super::contract::Role::Select));
            drop(work);

            #[cfg(test)]
            if selected {
                crate::experiment::tests::checkpoint("planning-selected");
            }
        }
    }

    fn workspace(&self, schema: &str) -> Result<ReadOnlyWorkspace<'_>, Status> {
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(self.until.saturating_sub(now));
        let end = self
            .deadline
            .min(Instant::now() + left.min(super::process::BUDGET));

        if self.cancel.load(Ordering::Acquire) {
            return Err(Status::Cancelled);
        }

        if Instant::now() >= end {
            return Err(Status::Timeout);
        }

        Ok(ReadOnlyWorkspace::prepare(
            &self.launch,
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
