//! The service owns one planning job across client disconnects. Each call
//! gets a fresh private workspace, one input and the same absolute deadline.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{
    Error, Submission, contract::Role, invalid, inventory::Excerpt, journal::Journal, record::Stop,
};
use crate::experiment::{
    process::Status,
    service::HomeLock,
    store::now_ms,
    worker::{Launch, ReadOnlyReply, ReadOnlyWorkspace},
};

pub(in crate::experiment) struct Active {
    pub id: String,
    pub draft: String,
    job: Arc<Job>,
    handle: JoinHandle<Result<(), Error>>,
}

impl Active {
    pub fn start(
        lock: &HomeLock,
        submission: Submission,
        owner: &str,
        build: &str,
    ) -> Result<Self, Error> {
        // Bind both clocks. A wall-clock correction during admission
        // cannot extend a short operator ceiling to the system maximum.
        let start = Instant::now();
        let journal = Journal::admit(lock.dir(), &submission, owner, build)?;
        let deadline = start + Duration::from_secs(journal.record.inputs.seconds);
        let id = submission.inputs.id.clone();
        let draft = submission.inputs.draft_id.clone();
        let job = Arc::new(Job {
            journal: Mutex::new(journal),
            cancel: AtomicBool::new(false),
            deadline,
            launch: submission.launch,
            path: OsString::from_vec(submission.path),
        });
        let worker = Arc::clone(&job);
        let handle = thread::Builder::new()
            .name("planning".into())
            .spawn(move || worker.run(submission.excerpts))?;
        Ok(Self {
            id,
            draft,
            job,
            handle,
        })
    }

    pub fn cancel(&self) -> Result<(), Error> {
        let mut journal = self.job.lock()?;

        if !journal.record.held() {
            return Err(invalid("planning already settled. Reopen the draft"));
        }

        journal.record.stop = Some(Stop::Cancelled);
        journal.save()?;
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

struct Job {
    journal: Mutex<Journal>,
    cancel: AtomicBool,
    deadline: Instant,
    launch: Box<Launch>,
    path: OsString,
}

impl Job {
    fn lock(&self) -> Result<MutexGuard<'_, Journal>, Error> {
        self.journal
            .lock()
            .map_err(|_| invalid("planning owner failed"))
    }

    fn run(&self, mut eligible: Vec<Excerpt>) -> Result<(), Error> {
        loop {
            let mut journal = self.lock()?;
            let Some(role) = journal.record.next() else {
                return Ok(());
            };

            if self.expired(&journal)? {
                journal.record.stop = Some(Stop::Expired);
                return journal.save();
            }

            journal.record.begin(role, now_ms()?)?;
            journal.save()?;
            #[cfg(test)]
            crate::experiment::tests::checkpoint("planning-intent");
            let attempt = journal
                .record
                .attempts
                .last()
                .ok_or_else(super::record::damaged)?;
            let id = attempt.id.clone();
            let model = journal.record.inputs.model().to_owned();
            let started = Instant::now();
            let workspace = self.workspace(role, journal.record.deadline_ms);
            let child = workspace.and_then(|w| w.start(&attempt.request));
            drop(journal);

            // A collection error leaves the intent outstanding. Neither the
            // original owner nor a successor may repeat it speculatively.
            let reply = ReadOnlyReply::collect(child, &model)?;
            let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let mut journal = self.lock()?;

            if journal.record.stop.is_none() && self.expired(&journal)? {
                journal.record.stop = Some(Stop::Expired);
            }

            journal
                .record
                .complete(&id, reply, elapsed, now_ms()?, &mut eligible)?;
            journal.save()?;
            drop(journal);

            #[cfg(test)]
            if role == Role::Select {
                crate::experiment::tests::checkpoint("planning-selected");
            }
        }
    }

    fn workspace(&self, role: Role, until: u64) -> Result<ReadOnlyWorkspace<'_>, Status> {
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(until.saturating_sub(now));
        let end = self
            .deadline
            .min(Instant::now() + left.min(super::process::BUDGET));
        Ok(ReadOnlyWorkspace::prepare(
            &self.launch,
            &self.path,
            &self.cancel,
            end,
            role.schema(),
        )?)
    }

    fn expired(&self, journal: &Journal) -> Result<bool, Error> {
        Ok(Instant::now() >= self.deadline || now_ms()? >= journal.record.deadline_ms)
    }
}
