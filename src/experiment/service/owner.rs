//! One request at a time changes admission. Only the evaluator runs on a
//! worker. Its journal mutex covers dispatch and commit, never client I/O.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

use super::super::{
    Error, Experiment, process,
    recovery::{self, Next},
    store::{self, Managed, Store, now_ms},
};
use super::registry::{Entry, Registry};
use super::view::{Listing, Snapshot};
use super::{Control, Reply, Request, invalid};

struct Worker {
    id: String,
    store: Arc<Mutex<Store>>,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<Result<String, Error>>,
}

impl Worker {
    fn start(store: Store, build: String) -> Result<Self, Error> {
        let id = store.journal.run_id.clone();
        let store = Arc::new(Mutex::new(store));
        let cancel = Arc::new(AtomicBool::new(false));
        let handle = thread::Builder::new().name("evaluation".into()).spawn({
            let store = Arc::clone(&store);
            let cancel = Arc::clone(&cancel);
            move || recovery::run_local(&store, &build, &cancel, true)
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
    index: Registry,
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
        if let Some(worker) = self.worker.take() {
            let _ = worker.handle.join();
        }
    }
}

impl Owner {
    pub fn open(home: &Path, build: &str) -> Result<Self, Error> {
        let mut owner = Self {
            build: build.to_owned(),
            index: Registry::open(home)?,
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
        if store.journal.pending.is_some() || published(store) {
            return Ok(());
        }
        match recovery::advance(store, false) {
            Ok(Next::Paused | Next::Need(_)) => {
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

    pub fn tick(&mut self) -> Result<(), Error> {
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
                Err(error) => Err(error),
            };
            if let Err(error) = settled {
                self.errors.insert(id, error.to_string());
            }
        }
        let now = now_ms()?;
        if let Some((id, _)) = self.expires.iter().find(|(_, deadline)| **deadline <= now) {
            self.reconcile(&self.index.lookup(id)?);
        }
        Ok(())
    }

    pub fn executing(&self) -> bool {
        self.worker.is_some()
    }

    fn available(&self, except: Option<&str>) -> Result<(), Error> {
        if let Some(w) = &self.worker {
            return Err(invalid(format!("busy executing {}", w.id)));
        }
        for entry in self.index.entries()? {
            if except == Some(&entry.id) {
                continue;
            }
            let run = entry
                .open(true)
                .map_err(|e| invalid(format!("busy: cannot account for {}: {e}", entry.id)))?;
            if run.active || !published(&run) {
                return Err(invalid(format!(
                    "busy: slot held by {}. Inspect with tho status {}",
                    entry.id, entry.id
                )));
            }
        }
        Ok(())
    }

    fn launch(&mut self, store: Store) -> Result<(), Error> {
        let worker = Worker::start(store, self.build.clone())?;
        self.expires.remove(&worker.id);
        self.errors.remove(&worker.id);
        self.worker = Some(worker);
        Ok(())
    }

    fn submit(&mut self, submission: &Path, out: &Path) -> Result<Reply, Error> {
        if !submission.is_absolute() || !out.is_absolute() {
            return Err(invalid("expected absolute client paths"));
        }
        let (out, dir) = store::paths(out)?;
        let path = out
            .to_str()
            .ok_or_else(|| invalid("managed paths must be UTF-8"))?;
        if let Some(entry) = self.index.find(path)? {
            let store = entry.open(true)?;
            if Experiment::load(submission, false)?.inputs.digests()
                != store.experiment.inputs.digests()
            {
                return Err(invalid("conflicting submission at this destination"));
            }
            // A lost reply gives no authority to resume the first submission.
            self.index.confirm(&entry)?;
            return Ok(accepted(&store));
        }
        self.available(None)?;
        super::super::bundle::check_destination(&out)?;
        if dir.try_exists()? {
            return Err(invalid("recovery directory already exists"));
        }
        let entry = self.index.reserve(path)?;
        #[cfg(test)]
        super::super::tests::checkpoint("reserved");
        let frozen = match Store::freeze(
            submission,
            &out,
            &self.build,
            || process::context(&process::search_path()),
            &AtomicBool::new(false),
            Some(&entry.id),
        ) {
            Ok(frozen) => frozen,
            Err(e) => {
                // A competing owner may have installed its own directory.
                // Only our provisional mapping belongs to this failed freeze.
                self.index.abort(&entry.id)?;
                return Err(e);
            }
        };
        let store = frozen.open()?;
        #[cfg(test)]
        super::super::tests::checkpoint("frozen");
        store.verify_owner()?;
        entry.verify(&store)?;
        self.index.confirm(&entry)?;
        let reply = accepted(&store);
        self.launch(store)?;
        #[cfg(test)]
        super::super::tests::checkpoint("accepted");
        Ok(reply)
    }

    fn control(&mut self, id: &str, control: Control) -> Result<(), Error> {
        let resume = match control {
            Control::Resume { trust_local: false } => {
                return Err(invalid("resume requires --trust-local"));
            }
            Control::Resume { trust_local: true } => true,
            _ => false,
        };
        let entry = self.index.lookup(id)?;
        if let Some(worker) = self.worker.as_ref().filter(|w| w.id == id) {
            let mut store = recovery::lock(&worker.store)?;
            store.verify_owner()?;
            entry.verify(&store)?;
            if resume {
                return match store.journal.managed {
                    Some(Managed::Open) => Ok(()),
                    Some(Managed::Paused) => {
                        Err(invalid("pause pending. Wait for the active step to settle"))
                    }
                    _ => Err(invalid("cancellation is permanent")),
                };
            }
            persist(&mut store, control)?;
            if control == Control::Cancel {
                worker.cancel.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        let mut store = self.index.open_owned(&entry)?;
        if !resume {
            persist(&mut store, control)?;
        }
        if store.journal.pending.is_some() {
            return if control == Control::Cancel {
                Ok(())
            } else {
                Err(invalid(recovery::UNCERTAIN))
            };
        }
        match recovery::advance(&mut store, false) {
            result @ (Ok(Next::Done(_)) | Err(Error::Unresolved(_))) => {
                self.errors.remove(id);
                self.expires.remove(id);
                // Match foreground resume's diagnostic for unresolved results.
                return if resume { result.map(|_| ()) } else { Ok(()) };
            }
            Err(error) => return Err(error),
            Ok(Next::Paused | Next::Need(_)) => {
                // A restored journal may have missed startup reconciliation.
                self.expires
                    .insert(id.to_owned(), store.journal.deadline_ms);
            }
        }
        if resume {
            self.available(Some(id))?;
            recovery::check_context(&store, &self.build, || {
                process::context(&process::search_path())
            })?;
            store.journal.managed = Some(Managed::Open);
            store.save()?;
            self.launch(store)?;
        }
        Ok(())
    }

    fn inspect(&self, entry: &Entry) -> Result<Snapshot, Error> {
        let store = entry.open(true)?;
        let executing = self.worker.as_ref().is_some_and(|w| w.id == entry.id);
        Snapshot::read(&store, executing, self.errors.get(&entry.id))
    }

    pub fn handle(&mut self, request: Request) -> Result<Reply, Error> {
        match request {
            Request::Ping => Ok(Reply::Ready(std::process::id())),
            Request::Stop if self.executing() => Err(invalid(
                "busy executing a run. Pause and wait, or explicitly cancel",
            )),
            Request::Stop => Ok(Reply::Stopped),
            Request::Submit { submission, out } => self.submit(&submission, &out),
            Request::List { limit, before } => {
                let (page, next) = self.index.page(limit, before.as_deref())?;
                let entries = page
                    .into_iter()
                    .map(|entry| match self.inspect(&entry) {
                        Ok(view) => Listing::Run(Box::new(view)),
                        Err(e) => Listing::Unavailable {
                            run_id: entry.id,
                            destination: entry.out,
                            diagnostic: e.to_string(),
                        },
                    })
                    .collect();
                Ok(Reply::List { entries, next })
            }
            Request::Status(id) => Ok(Reply::Status(Box::new(
                self.inspect(&self.index.lookup(&id)?)?,
            ))),
            Request::Control { id, action } => {
                self.control(&id, action)?;
                Ok(Reply::Status(Box::new(
                    self.inspect(&self.index.lookup(&id)?)?,
                )))
            }
        }
    }
}

fn accepted(store: &Store) -> Reply {
    Reply::Accepted {
        run_id: store.journal.run_id.clone(),
        deadline_unix_ms: store.journal.deadline_ms,
    }
}

fn published(store: &Store) -> bool {
    store
        .journal
        .publication
        .as_ref()
        .is_some_and(|p| p.acknowledged)
        && store.journal.pending.is_none()
}

fn persist(store: &mut Store, control: Control) -> Result<(), Error> {
    let journal = &mut store.journal;
    if journal.publication.is_some()
        || journal.closed.is_some()
        || journal.managed == Some(Managed::Cancelled)
    {
        return Ok(());
    }
    let state = match control {
        Control::Pause => Managed::Paused,
        Control::Cancel => Managed::Cancelled,
        Control::Resume { .. } => return Err(invalid("unexpected resume")),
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
