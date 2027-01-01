//! One request at a time changes admission. A single execution thread
//! supervises generation and evaluation. Its mutex never covers client I/O.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

use super::super::{
    Error, Review,
    bundle::Material,
    definition::{Grant, ResearchGrant},
    investigation::synthesis::Skip,
    planning, process,
    recovery::{self, Next},
    store::{self, Managed, Store, now_ms},
    worker,
};
use super::registry::{Entry, Registry};
use super::view::{self, Snapshot};
use super::{Control, HomeLock, Reply, Request, Source, invalid};

struct Worker {
    id: String,
    store: Arc<Mutex<Store>>,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<Result<String, Error>>,
}

impl Worker {
    fn start(
        store: Store,
        build: String,
        path: OsString,
        instance: String,
        home: Arc<HomeLock>,
        retry: Option<String>,
        grant: Option<Grant>,
    ) -> Result<Self, Error> {
        let id = store.journal.run_id.clone();
        let generate = matches!(store.material, Material::Awaiting(_));
        let store = Arc::new(Mutex::new(store));
        let cancel = Arc::new(AtomicBool::new(false));
        let handle = thread::Builder::new().name("investigation".into()).spawn({
            let store = Arc::clone(&store);
            let cancel = Arc::clone(&cancel);
            move || {
                let (launch, research) = match &grant {
                    Some(Grant::Generate(launch)) => (Some(launch), None),
                    Some(Grant::Research(grant)) => (
                        None,
                        Some((instance.as_str(), home.as_ref(), grant.as_ref())),
                    ),
                    None => (None, None),
                };

                if generate {
                    worker::generate(&store, &instance, retry.as_deref(), &cancel, launch, &path)?;
                }

                let result = recovery::run_local(&store, &build, &cancel, true, &path, research);
                #[cfg(test)]
                super::super::tests::checkpoint("cleanup");
                result
            }
        })?;
        Ok(Self {
            id,
            store,
            cancel,
            handle,
        })
    }
}

pub(super) struct Owner {
    build: String,
    instance: String,
    index: Registry,
    lock: Arc<HomeLock>,
    planning: Option<planning::Active>,
    planning_hold: Option<planning::Hold>,
    worker: Option<Worker>,
    // These are wake-ups and transient diagnostics, never evidence. Derive
    // them again from the per-run store on every service start.
    expires: BTreeMap<String, u64>,
    errors: BTreeMap<String, String>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        // Even an unexpected listener error must not abandon a live child.
        // Keep the service lock until the bounded execution has settled.
        if let Some(active) = self.planning.take() {
            let _ = active.join();
        }

        if let Some(worker) = self.worker.take() {
            let _ = worker.handle.join();
        }
    }
}

impl Owner {
    pub fn open(lock: Arc<HomeLock>, build: &str, instance: &str) -> Result<Self, Error> {
        let mut owner = Self {
            build: build.to_owned(),
            instance: instance.into(),
            index: Registry::open(lock.dir())?,
            planning: None,
            // Inspection stays available whatever this finds.
            planning_hold: planning::reconcile(&lock),
            lock,
            worker: None,
            expires: BTreeMap::new(),
            errors: BTreeMap::new(),
        };

        for entry in owner.index.entries()? {
            owner.reconcile(&entry);
        }

        Ok(owner)
    }

    // No authority to dispatch. A pause can become a cancellation while
    // the worker is cleaning up its cache after the last admission check.
    fn settle(&mut self, store: &mut Store) -> Result<(), Error> {
        if store.journal.outstanding() || settled(store) {
            return Ok(());
        }

        match recovery::advance(store, false) {
            Ok(Next::Paused | Next::Run(_) | Next::Generate) => {
                self.expires
                    .insert(store.journal.run_id.clone(), store.journal.deadline_ms);
            }
            Ok(Next::Done(_)) | Err(Error::Unresolved(_)) => {}
            Err(e) => return Err(e),
        }

        Ok(())
    }

    fn reconcile(&mut self, entry: &Entry) {
        let id = &entry.id;
        self.expires.remove(id);
        self.errors.remove(id);
        let result = self
            .index
            .open_owned(entry)
            .and_then(|mut store| self.settle(&mut store));
        match result {
            // A concurrent path reader can briefly prevent reconciliation.
            // Revisit the journal without ever granting dispatch authority.
            Err(Error::Inspecting) => {
                if let Ok(now) = now_ms() {
                    self.expires.insert(id.clone(), now + 200);
                }
            }
            Err(error) => {
                self.errors.insert(id.clone(), error.to_string());
            }
            Ok(()) => {}
        }
    }

    pub fn tick(&mut self) -> Result<bool, Error> {
        let mut active = self.executing();

        if let Some(job) = &self.planning {
            job.watch();
        }

        if self
            .planning
            .as_ref()
            .is_some_and(planning::Active::finished)
            && let Some(job) = self.planning.take()
            && job.join().is_err()
        {
            self.planning_hold = planning::reconcile(&self.lock);
        }

        if self.worker.as_ref().is_some_and(|w| w.handle.is_finished())
            && let Some(worker) = self.worker.take()
        {
            let id = worker.id;
            let result = worker
                .handle
                .join()
                .unwrap_or_else(|_| Err(invalid("execution worker failed")));
            let settled = match result {
                Ok(_) | Err(Error::Unresolved(_)) => {
                    let mut store = recovery::lock(&worker.store)?;
                    self.settle(&mut store)
                }
                Err(error) => {
                    // Only an uncertain attempt may hold the slot past its
                    // deadline. Close any other unfinished run on time.
                    if let Ok(store) = worker.store.lock()
                        && !store.journal.outstanding()
                        && !settled(&store)
                    {
                        self.expires.insert(id.clone(), store.journal.deadline_ms);
                    }

                    Err(error)
                }
            };
            if let Err(error) = settled {
                self.errors.insert(id, error.to_string());
            }
        }

        let now = now_ms()?;

        if let Some((id, _)) = self.expires.iter().find(|(_, deadline)| **deadline <= now) {
            self.reconcile(&self.index.lookup(id)?);
            active = true;
        }

        Ok(active)
    }

    pub fn executing(&self) -> bool {
        self.worker.is_some() || self.planning.is_some()
    }

    fn available(&self, except: Option<&str>) -> Result<(), Error> {
        if let Some(hold) = &self.planning_hold {
            return Err(invalid(hold.to_string()));
        }

        if let Some(job) = &self.planning {
            if let Some(hint) = job.experiment_hint(self.lock.dir()) {
                return Err(invalid(hint));
            }

            return Err(invalid(format!(
                "{} for {draft} holds the execution slot. Inspect with tho history {draft} and wait for completion",
                planning::kind(&job.id),
                draft = job.draft
            )));
        }

        if let Some(w) = &self.worker {
            return Err(invalid(format!("busy executing {}", w.id)));
        }

        managed_slot(&self.index, except)
    }

    fn launch(
        &mut self,
        store: Store,
        path: OsString,
        retry: Option<String>,
        grant: Option<Grant>,
    ) -> Result<(), Error> {
        let worker = Worker::start(
            store,
            self.build.clone(),
            path,
            self.instance.clone(),
            Arc::clone(&self.lock),
            retry,
            grant,
        )?;
        self.expires.remove(&worker.id);
        self.errors.remove(&worker.id);
        self.worker = Some(worker);
        Ok(())
    }

    fn plan(&mut self, job: planning::Task) -> Result<Reply, Error> {
        self.available(None)?;
        let id = job.id().to_owned();
        let active = planning::Active::start(&self.lock, job, &self.instance, &self.build)
            .inspect_err(|_| self.planning_hold = planning::reconcile(&self.lock))?;
        self.planning = Some(active);
        Ok(Reply::Planning(id))
    }

    fn submit(
        &mut self,
        submission: &Source,
        out: &Path,
        inputs: &str,
        search: OsString,
    ) -> Result<Reply, Error> {
        if !submission.is_absolute() || !out.is_absolute() {
            return Err(invalid("expected absolute client paths"));
        }

        let (out, dir) = store::paths(out)?;
        let path = out
            .to_str()
            .ok_or_else(|| invalid("managed paths must be UTF-8"))?;

        if let Some(entry) = self.index.find(path)? {
            let store = entry.open(true).map_err(|e| {
                invalid(format!(
                    "{} unavailable ({e}). Preserve the original destination and inspect tho list",
                    entry.id
                ))
            })?;

            if inputs != store.identity()? {
                return Err(invalid(format!(
                    "conflicting submission at this destination. Inspect tho status {} or choose a new output",
                    entry.id
                )));
            }

            // A lost reply gives no authority to resume the first submission.
            self.index.confirm(&entry)?;
            return Ok(accepted(&store));
        }

        let rejected = |e: Error| {
            invalid(format!(
                "submission not accepted ({e}). Check inputs and tho list before retrying"
            ))
        };
        self.available(None).map_err(rejected)?;
        super::super::bundle::check_destination(&out).map_err(rejected)?;

        if dir.try_exists()? {
            return Err(rejected(invalid("recovery directory already exists")));
        }

        let grant = Grant::submitted(submission, &search).map_err(rejected)?;
        let binding = grant.as_ref().and_then(Grant::binding);
        let entry = self.index.reserve(path).map_err(rejected)?;
        #[cfg(test)]
        super::super::tests::checkpoint("reserved");
        let frozen = match Store::freeze(
            || submission.resolve(&search),
            &out,
            &self.build,
            || process::context(&search),
            &AtomicBool::new(false),
            Some((&entry.id, inputs, binding)),
        ) {
            Ok(frozen) => frozen,
            Err(e) => {
                // A competing owner may have installed its own directory.
                // Only our provisional mapping belongs to this failed freeze.
                self.index.abort(&entry.id)?;
                return Err(rejected(e));
            }
        };
        let installed = |e: Error| {
            invalid(format!(
                "{} frozen, acceptance unconfirmed ({e}). Inspect with tho status {}",
                entry.id, entry.id
            ))
        };
        let store = frozen.open().map_err(&installed)?;
        #[cfg(test)]
        super::super::tests::checkpoint("frozen");
        store.verify_owner().map_err(&installed)?;
        entry.verify(&store).map_err(&installed)?;
        self.index.confirm(&entry).map_err(&installed)?;
        let reply = accepted(&store);
        #[cfg(test)]
        super::super::tests::checkpoint("dispatch");
        self.launch(store, search, None, grant).map_err(|e| {
            invalid(format!(
                "{} accepted, dispatch failed ({e}). Inspect with tho status {}",
                entry.id, entry.id
            ))
        })?;
        #[cfg(test)]
        super::super::tests::checkpoint("accepted");
        Ok(reply)
    }

    fn control(&mut self, id: &str, control: Control, path: OsString) -> Result<(), Error> {
        let resume = match &control {
            Control::Research {
                trust_local: false, ..
            }
            | Control::Resume {
                trust_local: false, ..
            } => {
                return Err(invalid("resume requires --trust-local"));
            }
            Control::Retry {
                trust_local: false, ..
            } => return Err(invalid("retry requires --trust-local")),
            Control::Resume { .. }
            | Control::Retry { .. }
            | Control::Generate(_)
            | Control::Research { .. } => true,
            _ => false,
        };
        let entry = self.index.lookup(id)?;

        if let Some(worker) = self.worker.as_ref().filter(|w| w.id == id) {
            let mut store = recovery::lock(&worker.store)?;
            store.verify_owner()?;
            entry.verify(&store)?;

            if matches!(control, Control::Retry { .. }) {
                return Err(invalid("worker retry requires a settled failed attempt"));
            }

            if resume {
                validate_control(&store, &control)?;
                return match store.journal.managed {
                    Some(Managed::Open) => Ok(()),
                    Some(Managed::Paused) => {
                        Err(invalid("pause pending. Wait for the active step to settle"))
                    }
                    _ => Err(invalid("cancellation is permanent")),
                };
            }

            persist(&mut store, &control)?;

            if control == Control::Cancel {
                worker.cancel.store(true, Ordering::Relaxed);
            }

            return Ok(());
        }

        let mut store = self.index.open_owned(&entry)?;

        if !resume {
            persist(&mut store, &control)?;
        }

        if store.journal.outstanding() {
            return if control == Control::Cancel {
                Ok(())
            } else if store.journal.worker_outstanding() {
                Err(invalid(worker::UNCERTAIN))
            } else {
                Err(invalid(recovery::UNCERTAIN))
            };
        }

        let retry = match &control {
            Control::Retry { attempt_id, .. } => {
                if store.journal.retry_id() != Some(attempt_id) || store.journal.closed.is_some() {
                    return Err(invalid("stale or unauthorized worker retry"));
                }

                Some(attempt_id.clone())
            }
            _ => None,
        };

        match recovery::advance(&mut store, false) {
            result @ (Ok(Next::Done(_)) | Err(Error::Unresolved(_))) => {
                self.errors.remove(id);
                self.expires.remove(id);
                // Match foreground resume's diagnostic for unresolved results.
                return if resume { result.map(|_| ()) } else { Ok(()) };
            }
            Err(error) => return Err(error),
            Ok(Next::Paused | Next::Run(_) | Next::Generate) => {
                // A restored journal may have missed startup reconciliation.
                self.expires
                    .insert(id.to_owned(), store.journal.deadline_ms);
            }
        }

        // Local publication needs no executable or environment once
        // the last experiment is committed. Startup cannot choose this.
        if store.journal.synthesis_ready() && matches!(control, Control::Resume { .. }) {
            validate_control(&store, &control)?;
            store.skip_synthesis(Skip::LocalOnly)?;
            self.errors.remove(id);
            self.expires.remove(id);
            return recovery::advance(&mut store, false).map(|_| ());
        }

        if resume {
            validate_control(&store, &control)?;

            if store.journal.managed == Some(Managed::Paused) && store.journal.retry_id().is_some()
            {
                if retry.is_some() {
                    return Err(invalid("paused. Use trusted resume before retry"));
                }

                // Clear the pause without authorizing a second attempt.
                store.journal.managed = Some(Managed::Open);
                return store.save();
            }

            if store.journal.retry_id() != retry.as_deref() {
                return Err(invalid(
                    "explicit worker retry required. Inspect tho status by ID",
                ));
            }

            self.available(Some(id))?;
            recovery::check_context(&store, &self.build, || process::context(&path))?;
            let launch = match control {
                Control::Generate(launch) => Some(Grant::Generate(*launch)),
                Control::Research {
                    launch,
                    environment,
                    ..
                } => {
                    let plan_id = store
                        .journal
                        .approved_plan_id
                        .as_deref()
                        .ok_or(Error::PlanApproval)?;
                    let grant = ResearchGrant::bind(&environment, &launch, &path, plan_id)?;
                    grant.authorize(
                        store.journal.plan.as_ref(),
                        store.journal.research_binding_sha256.as_deref(),
                    )?;
                    Some(Grant::Research(grant))
                }
                Control::Resume {
                    candidate_sha256, ..
                } => {
                    store.journal.approved_candidate_sha256 = candidate_sha256;
                    None
                }
                _ => None,
            };
            store.journal.managed = Some(Managed::Open);
            store.save()?;
            self.launch(store, path, retry, launch)?;
        }

        Ok(())
    }

    fn inspect(&self, entry: &Entry) -> Result<Snapshot, Error> {
        let inspection = recovery::Inspection::read(entry.open(true)?)?;
        let executing = self.worker.as_ref().is_some_and(|w| w.id == entry.id);
        Snapshot::read(inspection, executing, self.errors.get(&entry.id))
    }

    // Only the request that holds the slot can be accounted for, and only
    // while no job runs. The hold is read again from the saved record.
    fn settle_planning(&mut self, id: String) -> Result<Reply, Error> {
        if let Some(hold @ planning::Hold::Unreadable { .. }) = &self.planning_hold {
            return Err(invalid(hold.to_string()));
        }

        let unsettled = matches!(
            &self.planning_hold,
            Some(planning::Hold::Unsettled { proposal, .. }) if *proposal == id
        );

        if self.planning.is_some() || !unsettled {
            return Err(invalid(
                "no verified unsettled planning call with that ID. Check tho history DRAFT_ID and preserve the journal",
            ));
        }

        planning::settle(&self.lock, &id)?;
        self.planning_hold = planning::reconcile(&self.lock);
        Ok(Reply::Planning(id))
    }

    pub fn handle(&mut self, request: Request) -> Result<Reply, Error> {
        match request {
            Request::Hello | Request::Start => Err(invalid("unexpected negotiation")),
            Request::QualificationStatus => {
                self.available(None)?;
                let report = process::go::reviewed(self.lock.dir())
                    .ok()
                    .map(|s| s.report_sha256);
                Ok(Reply::QualificationBoundary(report))
            }
            Request::Planning(job) => self.plan(job),
            Request::CancelPlanning(id) => {
                let active = self
                    .planning
                    .as_ref()
                    .ok_or_else(|| invalid("planning no longer active. Reopen the draft"))?;
                active.cancel(&id)?;
                Ok(Reply::Planning(id))
            }
            Request::SettlePlanning(id) => self.settle_planning(id),
            Request::Stop | Request::Retire => match (&self.planning, &self.worker) {
                (Some(job), _) => Err(invalid(
                    job.experiment_hint(self.lock.dir()).unwrap_or_else(|| {
                        format!(
                            "busy planning for {draft}. Inspect with tho history {draft} and wait for completion",
                            draft = job.draft
                        )
                    }),
                )),
                (None, Some(worker)) => Err(invalid(format!(
                    "busy executing {}. Wait for completion or use the original build to pause or cancel",
                    worker.id
                ))),
                (None, None) => Ok(Reply::Stopped),
            },
            Request::Submit {
                submission,
                out,
                inputs,
                path,
            } => self.submit(&submission, &out, &inputs, OsString::from_vec(path)),
            Request::List { .. } | Request::Status(_) | Request::Candidate(_) => {
                view::discover(Some(&self.index), &request, |entry| self.inspect(entry))
            }
            Request::Attach(id) => {
                let entry = self.index.lookup(&id)?;

                if !self.worker.as_ref().is_some_and(|w| w.id == id) {
                    self.reconcile(&entry);
                }

                Ok(Reply::Status(Box::new(self.inspect(&entry)?)))
            }
            Request::Control { id, action, path } => {
                self.control(&id, action, OsString::from_vec(path))?;
                Ok(Reply::Status(Box::new(
                    self.inspect(&self.index.lookup(&id)?)?,
                )))
            }
        }
    }
}

// A trusted resume alone cannot spend an unstarted provider turn.
// Generation never includes local execution authority.
fn validate_control(store: &Store, control: &Control) -> Result<(), Error> {
    let j = &store.journal;

    let unstarted = if j.research_attempts().is_empty() {
        j.needs_research_grant(None)
    } else {
        j.needs_research_grant(Review::journal(j, store.material.contract())?.finding())
    };

    match control {
        Control::Research { launch, .. } if unstarted || j.synthesis_ready() => {
            worker::authorize(j.plan.as_ref(), Some(launch))
        }
        Control::Research { .. } => Err(invalid(
            "paired approval requires an unstarted research turn",
        )),
        Control::Resume { .. } if unstarted => {
            let policy = j
                .plan
                .as_ref()
                .and_then(|p| p.effective.research())
                .ok_or(Error::ResearchApproval)?;
            Err(invalid(format!(
                "unstarted research requires --trust-local {} and the matching environment",
                policy.grant()
            )))
        }
        Control::Generate(launch) => {
            if !j.worker_attempts.is_empty() || !matches!(store.material, Material::Awaiting(_)) {
                return Err(invalid(
                    "provider generation requires an unstarted assignment",
                ));
            }

            worker::authorize(j.plan.as_ref(), Some(launch))
        }
        Control::Resume {
            candidate_sha256, ..
        } if let Some(live) = j.assignment().and_then(|a| a.runtime.live()) => {
            let digest = j.input_sha256.get("candidate").ok_or_else(|| invalid(format!(
                "no accepted candidate. Only unstarted generation can resume with {} and the matching environment", live.provider.info().grant
            )))?;

            if candidate_sha256.as_ref() != Some(digest) {
                return Err(invalid(
                    "review the frozen source with tho candidate and supply its matching --candidate-sha256",
                ));
            }

            Ok(())
        }
        Control::Resume {
            candidate_sha256: Some(_),
            ..
        } => Err(invalid("--candidate-sha256 requires a live assignment")),
        _ => Ok(()),
    }
}

pub(super) fn accepted(store: &Store) -> Reply {
    Reply::Accepted {
        run_id: store.journal.run_id.clone(),
        deadline_unix_ms: store.journal.deadline_ms,
        plan_id: store.journal.plan_id(),
    }
}

/// Use the same rule under the idle home's shared lock and under
/// the live owner's exclusive lock. Neither path repairs a reservation.
pub(super) fn managed_slot(index: &Registry, except: Option<&str>) -> Result<(), Error> {
    for entry in index.entries()? {
        if except == Some(&entry.id) {
            continue;
        }

        let run = entry
            .open(true)
            .map_err(|e| invalid(format!("busy: cannot account for {}: {e}", entry.id)))?;
        if run.active || !settled(&run) {
            return Err(invalid(format!(
                "busy: slot held by {}. Inspect with tho status {}",
                entry.id, entry.id
            )));
        }
    }

    Ok(())
}

fn settled(store: &Store) -> bool {
    store.journal.worker_failed()
        || (store
            .journal
            .publication
            .as_ref()
            .is_some_and(|p| p.acknowledged)
            && !store.journal.outstanding())
}

fn persist(store: &mut Store, control: &Control) -> Result<(), Error> {
    let journal = &mut store.journal;

    if journal.worker_failed()
        || journal.publication.is_some()
        || journal.closed.is_some()
        || journal.managed == Some(Managed::Cancelled)
    {
        return Ok(());
    }

    let state = match control {
        Control::Pause => Managed::Paused,
        Control::Cancel => Managed::Cancelled,
        Control::Resume { .. }
        | Control::Retry { .. }
        | Control::Generate(_)
        | Control::Research { .. } => {
            return Err(invalid("unexpected resume"));
        }
    };

    if journal.managed != Some(state) {
        let prev = journal.managed.replace(state);
        if let Err(e) = store.save() {
            store.journal.managed = prev;
            return Err(e);
        }
    }

    Ok(())
}

#[cfg(test)]
pub(in crate::experiment) fn cancellation_hints(
    lock: &Arc<HomeLock>,
    start: impl FnOnce() -> (planning::Active, std::sync::mpsc::Sender<()>),
) -> [[String; 2]; 2] {
    let mut owner = Owner::open(Arc::clone(lock), "offline", "test").unwrap();
    let (active, resume) = start();
    let id = active.id.clone();
    owner.planning = Some(active);
    let messages = [false, true].map(|cancel| {
        if cancel {
            owner.handle(Request::CancelPlanning(id.clone())).unwrap();
        }

        [Request::QualificationStatus, Request::Stop]
            .map(|request| owner.handle(request).err().unwrap().to_string())
    });
    resume.send(()).unwrap();
    owner.planning.take().unwrap().join().unwrap();
    messages
}
