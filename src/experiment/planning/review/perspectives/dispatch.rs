//! Run one round on its owner. Every agent keeps its own workspace while
//! the round shares one deadline, one cancellation and one saved record.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use super::{
    super::{Error, invalid, planning},
    Submission,
    contract::Request,
    journal::Journal,
    record::damaged,
    terms::{Terms, changed},
};
use crate::experiment::{
    definition::agents::DraftSettings,
    planning::record::Stop,
    process::{BUDGET, Status},
    service::HomeLock,
    store::now_ms,
    worker::{Launch, ReadOnlyReply, ReadOnlyWorkspace},
};

pub(in crate::experiment::planning) struct Job {
    pub draft: String,
    state: Mutex<State>,
    cancel: AtomicBool,
    deadline: Instant,
    until: u64,
    home: PathBuf,
    terms: Terms,
    request: Request,
    launches: Vec<Launch>,
    path: OsString,
}

impl Job {
    /// Admission starts no process. Each launch has its own intent.
    pub fn admit(
        lock: &HomeLock,
        job: Submission,
        owner: &str,
        build: &str,
        start: Instant,
    ) -> Result<Self, Error> {
        let home = lock.dir();
        let request = job.request(home)?;
        let journal = Journal::admit(home, &job, &request, owner, build)?;
        let terms = job.inputs.terms;
        Ok(Self {
            draft: job.stamp.source.draft,
            deadline: start + Duration::from_secs(terms.seconds),
            until: journal.record.deadline_ms,
            state: Mutex::new(State {
                journal,
                lost: false,
            }),
            cancel: AtomicBool::new(false),
            home: home.into(),
            terms,
            request,
            launches: job.launches,
            path: OsString::from_vec(job.path),
        })
    }

    pub fn cancel(&self) -> Result<(), Error> {
        self.lock()?.journal.update(|round| round.cancel())?;
        self.cancel.store(true, Ordering::Release);
        Ok(())
    }

    /// A lower limit changes only when an agent starts. Wait for every
    /// sibling, so one failure cannot orphan or hide another answer.
    pub fn run(&self) -> Result<(), Error> {
        thread::scope(|scope| {
            let agents: Vec<_> = (0..self.terms.parallel)
                .map(|i| {
                    thread::Builder::new()
                        .name(format!("perspective-{}", i + 1))
                        .spawn_scoped(scope, || self.work())
                })
                .collect();

            let mut outcome = Ok(());

            for agent in agents {
                let result = agent.map_err(Error::from).and_then(|handle| {
                    handle
                        .join()
                        .map_err(|_| invalid("a research agent was interrupted"))?
                });
                outcome = outcome.and(result);
            }

            outcome
        })
    }

    fn work(&self) -> Result<(), Error> {
        loop {
            let mut state = self.lock()?;
            let Some(index) = self.next(&mut state)? else {
                return Ok(());
            };
            let launch = self.launches.get(index).ok_or_else(damaged)?;
            state
                .journal
                .update(|round| round.begin(index, now_ms()?))?;

            #[cfg(test)]
            crate::experiment::tests::checkpoint("perspective-intent");

            // Hold the lock across the spawn. No sibling can then inherit
            // this child's pipes, and no launch can pass a cancellation.
            let started = Instant::now();
            let child = self.workspace(launch).and_then(|w| w.start(&self.request));
            drop(state);

            let model = self.terms.assignments[index].model();
            let reply = ReadOnlyReply::collect(child, model, launch, || self.send(index));

            #[cfg(test)]
            crate::experiment::tests::checkpoint("perspective-replied");

            let mut state = self.lock()?;
            // Uncertain cleanup leaves this intent open for a person. The
            // siblings already running can still finish and be saved.
            let reply = reply.inspect_err(|_| state.lost = true)?;
            let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let expired = self.expired()?;
            state
                .journal
                .update(|round| {
                    round.complete(index, &self.request, reply, elapsed, now_ms()?, expired)
                })
                .inspect_err(|_| state.lost = true)?;
        }
    }

    fn next(&self, state: &mut State) -> Result<Option<usize>, Error> {
        if state.lost {
            return Ok(None);
        }

        let next = state.journal.record.next();

        if next.is_some() && self.expired()? {
            state.journal.update(|round| {
                round.stop = Some(Stop::Expired);
                Ok(())
            })?;
            return Ok(None);
        }

        Ok(next)
    }

    // A login check can outlive a settings change or a cancellation. Save
    // that the prompt is leaving before the generation process gets it.
    fn send(&self, index: usize) -> Result<MutexGuard<'_, State>, Status> {
        #[cfg(test)]
        crate::experiment::tests::checkpoint("perspective-login");

        let mut state = self.lock().map_err(unavailable)?;
        self.ready()?;
        state
            .journal
            .update(|round| round.sent(index, now_ms()?))
            .map_err(unavailable)?;
        Ok(state)
    }

    fn ready(&self) -> Result<(), Status> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(Status::Cancelled);
        }

        self.recheck().map_err(unavailable)?;

        if self.expired().map_err(unavailable)? {
            return Err(Status::Timeout);
        }

        Ok(())
    }

    fn recheck(&self) -> Result<(), Error> {
        let settings =
            DraftSettings::research(&self.home, &planning::open(&self.home)?, &self.draft)?;
        let terms = Terms::bind(&settings, &self.terms.names(), &self.launches, &self.path)?;

        if terms != self.terms {
            return Err(changed());
        }

        Ok(())
    }

    fn workspace(&self, launch: &Launch) -> Result<ReadOnlyWorkspace<'_>, Status> {
        self.ready()?;
        let now = now_ms().map_err(|_| Status::Timeout)?;
        let left = Duration::from_millis(self.until.saturating_sub(now));
        let end = self.deadline.min(Instant::now() + left.min(BUDGET));
        Ok(ReadOnlyWorkspace::prepare(
            launch,
            &self.path,
            &self.cancel,
            end,
            self.request.material().basis().schema(),
        )?)
    }

    fn expired(&self) -> Result<bool, Error> {
        Ok(Instant::now() >= self.deadline || now_ms()? >= self.until)
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, Error> {
        self.state
            .lock()
            .map_err(|_| invalid("perspectives owner failed"))
    }
}

struct State {
    journal: Journal,
    /// One launch may still be running or billed. Start nothing after it.
    lost: bool,
}

fn unavailable(_: Error) -> Status {
    Status::Io("worker I/O failed".into())
}

impl Submission {
    // Build the input once from the saved plan. Admission checks its digest
    // inside the transaction, and every agent then gets these bytes.
    fn request(&self, home: &Path) -> Result<Request, Error> {
        let review = super::super::Review::load(home, &self.stamp.source.proposal)?;
        Request::admissible(&review, &self.inputs.question)
    }
}
