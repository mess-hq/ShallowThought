//! One private database per destination. The complete, bounded attempt log
//! fits in one checksummed row. This also protects the *end* of the prefix:
//! losing the last intent must never look like permission to launch again.

mod research;
mod synthesis;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, params};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};

use super::bundle::{self, Checks, FILE_LIMIT, Material, digest};
use super::plan::{self, Plan};
use super::process::{LIMIT, Status};
use super::{Capture, Error, Experiment, Review, Step, investigation, unique, worker};

const LEGACY_SCHEMA: i64 = 1;
const NAMED_SCHEMA: i64 = 2;

const DATABASE: &str = "run.sqlite3";

pub(super) fn now_ms() -> Result<u64, Error> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Invalid("invalid system clock".into()))?
        .as_millis() as u64)
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Intent {
    pub id: String,
    pub step: Step,
    pub command: [String; 3],
    pub started_ms: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Completed {
    pub intent: Intent,
    pub elapsed_ms: u64,
    pub capture: Capture,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Publication {
    pub sha256: String,
    pub acknowledged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepared_ms: Option<u64>,
}

// Only an explicit, live service request authorizes dispatch. Open describes
// admission, never authority to execute after losing the owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Managed {
    Open,
    Paused,
    Cancelled,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<Managed>,
    destination: Vec<u8>,
    pub build: String,
    pub context: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    pub deadline_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    #[serde(deserialize_with = "unique::map")]
    pub input_sha256: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worker_attempts: Vec<worker::Attempt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_candidate_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_plan_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research_binding_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<investigation::Selection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research: Option<Box<investigation::research::Attempt>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<investigation::research::Attempt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<investigation::Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synthesis: Option<investigation::synthesis::Checkpoint>,
    pub completed: Vec<Completed>,
    pub pending: Option<Intent>,
    pub publication: Option<Publication>,
    pub closed: Option<Status>,
}

impl Journal {
    pub fn investigation(&self) -> Option<&investigation::Spec> {
        self.plan.as_ref()?.effective.investigation.as_ref()
    }

    pub fn investigation_start(&self) -> Result<u64, Error> {
        self.started_ms
            .ok_or_else(|| Error::Invalid("missing investigation start".into()))
    }

    fn verify_schedule(&self, next: Option<(Step, u64)>) -> Result<(), Error> {
        let admissions = self
            .completed
            .iter()
            .map(|c| &c.intent)
            .chain(&self.pending)
            .map(|i| (i.step, i.started_ms))
            .chain(next);
        investigation::verify_schedule(
            self.investigation_start()?,
            self.deadline_ms,
            self.budget(),
            admissions.map(|(step, time)| (step, Some(time))),
            self.research_attempts(),
        )
    }

    pub fn probe(&self, step: Step) -> Result<Option<&str>, Error> {
        match self.investigation() {
            Some(spec) => spec.probe(self.selection.as_ref(), &self.decisions, step),
            None => Ok(None),
        }
    }

    pub fn assignment(&self) -> Option<&worker::Assignment> {
        self.plan.as_ref()?.effective.assignment.as_ref()
    }

    fn schema(&self) -> i64 {
        if let Some(task) = self.assignment() {
            i64::from(task.runtime.evidence_version())
        } else if let Some(spec) = self.investigation() {
            i64::from(spec.format().version)
        } else if self.plan.is_some() {
            NAMED_SCHEMA
        } else {
            LEGACY_SCHEMA
        }
    }

    pub fn requires_review(&self) -> bool {
        self.assignment()
            .is_some_and(|a| a.runtime.live().is_some())
    }

    pub fn pending_worker(&self) -> Option<&worker::Attempt> {
        self.worker_attempts
            .last()
            .filter(|a| a.completion.is_none())
    }

    pub fn research_attempts(&self) -> &[investigation::research::Attempt] {
        self.research
            .as_deref()
            .map_or(&self.turns, std::slice::from_ref)
    }

    pub fn pending_research(&self) -> Option<&investigation::research::Attempt> {
        self.research_attempts()
            .last()
            .filter(|a| a.completion.is_none())
    }

    pub fn outstanding(&self) -> bool {
        self.pending.is_some() || self.worker_outstanding()
    }

    pub fn worker_outstanding(&self) -> bool {
        self.pending_worker().is_some()
            || self.pending_research().is_some()
            || self.pending_synthesis().is_some()
    }

    pub fn retry_id(&self) -> Option<&str> {
        let last = self.worker_attempts.last()?;
        (self.worker_attempts.len() < self.assignment()?.max_attempts
            && last.disposition() == Some(&worker::Disposition::Retryable))
        .then_some(&last.id)
    }

    // A settled terminal worker failure has no comparison to publish.
    pub fn worker_failed(&self) -> bool {
        self.assignment().is_some()
            && !worker::accepted(&self.worker_attempts)
            && !self.outstanding()
            && (self.closed.is_some()
                || (!self.worker_attempts.is_empty() && self.retry_id().is_none()))
    }

    pub fn plan_id(&self) -> Option<String> {
        self.plan.as_ref().map(|p| p.plan_id.clone())
    }

    pub fn budget(&self) -> Duration {
        plan::budget(self.plan.as_ref())
    }
}

pub(super) struct Store {
    pub out: PathBuf,
    pub dir: PathBuf,
    pub active: bool,
    db: Connection,
    _snapshot: Option<tempfile::TempDir>,
    // An advisory lock spans execution, never a SQLite transaction. The
    // descriptor is close-on-exec. Losing the lock says nothing about a child.
    owner: Option<DirectoryLock>,
    identity: (u64, u64),
    checksum: String,
    pub journal: Journal,
    pub material: Material,
}

pub(super) fn paths(out: &Path) -> Result<(PathBuf, PathBuf), Error> {
    let name = out
        .file_name()
        .ok_or_else(|| Error::Invalid("expected an output directory name".into()))?;
    let parent = bundle::parent(out).canonicalize()?;
    let mut sibling = OsString::from(".");
    sibling.push(name);
    sibling.push(".tho");
    Ok((parent.join(name), parent.join(sibling)))
}

/// A shared or exclusive lock that ends with this guard.
pub(super) struct DirectoryLock(pub(super) File);

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // A concurrent spawn can hold a duplicate until exec. Closing only
        // our descriptor would leave the lock in place until then.
        let _ = self.0.unlock();
    }
}

// Only an execution owner can exclude a shared probe. A failed exclusive
// probe alone could just mean another process is taking a snapshot.
fn lock(dir: &Path, read_only: bool) -> Result<Option<DirectoryLock>, Error> {
    let file = File::open(dir)?;

    if !read_only {
        match file.try_lock() {
            Ok(()) => return Ok(Some(DirectoryLock(file))),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }

    let shared = match file.try_lock_shared() {
        Ok(()) => Some(DirectoryLock(file)),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(e)) => return Err(e.into()),
    };

    if read_only {
        return Ok(shared);
    }

    if shared.is_some() {
        Err(Error::Inspecting)
    } else {
        Err(Error::Invalid("another owner is advancing this run".into()))
    }
}

pub(super) fn random_id(db: &Connection) -> Result<String, Error> {
    Ok(db.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?)
}

// The rename commits the freeze. Keep the directory lock across the
// subsequent reopen, which can fail independently of installation.
pub(super) struct Frozen {
    out: PathBuf,
    dir: PathBuf,
    owner: Option<DirectoryLock>,
}

impl Frozen {
    pub fn open(self) -> Result<Store, Error> {
        #[cfg(test)]
        super::tests::checkpoint("installed");
        Store::load(self.out, self.dir, self.owner, false)
    }
}

pub(super) fn open_database(
    dir: &Path,
    name: &str,
    read_only: bool,
    locked: bool,
) -> Result<(Connection, Option<tempfile::TempDir>), Error> {
    // SQLite cannot read through a hot rollback journal without writing.
    // With a shared lock held, both files are stable. Recover a disposable
    // copy for inspection only, leaving even the journal untouched.
    let rollback = format!("{name}-journal");
    let snapshot = if read_only && locked && dir.join(&rollback).try_exists()? {
        // SQLite NOFOLLOW also checks the parents (e.g. macOS /var).
        let tmp = super::private_dir(&std::env::temp_dir().canonicalize()?)?;

        for name in [name, &rollback] {
            let file = dir.join(name);

            if !file.symlink_metadata()?.is_file() {
                return Err(Error::Invalid(format!("invalid recovery file {name}")));
            }

            fs::copy(file, tmp.path().join(name))?;
        }

        Some(tmp)
    } else {
        None
    };
    let access = if read_only && snapshot.is_none() {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let root = snapshot.as_ref().map_or(dir, |t| t.path());
    let db =
        Connection::open_with_flags(root.join(name), access | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    Ok((db, snapshot))
}

impl Store {
    pub fn freeze(
        resolve: impl FnOnce() -> Result<(Material, Option<Plan>), Error>,
        out: &Path,
        build: &str,
        context: impl FnOnce() -> std::io::Result<String>,
        cancel: &AtomicBool,
        managed: Option<(&str, &str, Option<&str>)>,
    ) -> Result<Frozen, Error> {
        let started_ms = now_ms()?;
        let (out, dir) = paths(out)?;
        bundle::check_destination(&out)?;

        if dir.try_exists()? {
            return Err(Error::Invalid(
                "run already exists. Use tho status on the intended destination".into(),
            ));
        }

        let (material, plan) = resolve()?;

        if managed.is_none() && matches!(material, Material::Awaiting(_)) {
            return Err(Error::Invalid(
                "worker assignment requires a managed owner".into(),
            ));
        }

        let deadline_ms = started_ms + plan::budget(plan.as_ref()).as_millis() as u64;

        if let Some((_, expected, _)) = managed
            && material.identity(plan.as_ref())? != expected
        {
            return Err(Error::Invalid(
                "submission changed before acceptance. Inspect the inputs".into(),
            ));
        }

        let approved_plan_id = if plan
            .as_ref()
            .is_some_and(|p| p.effective.investigation.is_some())
        {
            let (_, approved, _) = managed
                .ok_or_else(|| Error::Invalid("investigation requires a managed owner".into()))?;
            Some(approved.to_owned())
        } else {
            None
        };

        // Old direct worker journals omit this private field. Adaptive
        // resumes must match the installation used at approval for both roles.
        let research_binding_sha256 = plan
            .as_ref()
            .and_then(|p| p.effective.research())
            .filter(|policy| policy.requires_binding())
            .and_then(|_| managed?.2.map(str::to_owned));

        // No partial run is discoverable and a competing start cannot replace
        // an earlier one. Close SQLite before moving the initialized directory.
        let tmp = super::private_dir(bundle::parent(&out))?;
        let owner = lock(tmp.path(), false)?;
        let mut db = Connection::open(tmp.path().join(DATABASE))?;
        let cancelled = cancel.load(Ordering::Relaxed);
        let journal = Journal {
            run_id: match managed {
                Some((id, _, _)) => id.to_owned(),
                None => random_id(&db)?,
            },
            managed: managed.map(|_| Managed::Open),
            destination: out.as_os_str().as_bytes().to_vec(),
            build: build.to_owned(),
            context: if cancelled { String::new() } else { context()? },
            started_ms: approved_plan_id.as_ref().map(|_| started_ms),
            deadline_ms,
            plan,
            input_sha256: material.digests(),
            worker_attempts: vec![],
            approved_candidate_sha256: None,
            approved_plan_id,
            research_binding_sha256,
            selection: None,
            research: None,
            turns: Vec::new(),
            decisions: Vec::new(),
            synthesis: None,
            completed: vec![],
            pending: None,
            publication: None,
            closed: cancelled.then_some(Status::Cancelled),
        };
        let bytes = serde_json::to_vec(&journal)?;
        let tx = db.transaction()?;
        // Older owners must not silently recover a named run with the
        // legacy five-minute budget or publish it without its plan.
        tx.pragma_update(None, "user_version", journal.schema())?;
        tx.execute_batch("CREATE TABLE inputs(name TEXT PRIMARY KEY, data BLOB NOT NULL) STRICT;
            CREATE TABLE run(id INTEGER PRIMARY KEY CHECK(id=1), journal BLOB NOT NULL, sha256 TEXT NOT NULL) STRICT;")?;

        for (name, data) in material.files() {
            tx.execute("INSERT INTO inputs VALUES (?,?)", (name, data))?;
        }

        tx.execute("INSERT INTO run VALUES (1,?,?)", (&bytes, digest(&bytes)))?;
        tx.commit()?;
        drop(db);
        #[cfg(test)]
        super::tests::checkpoint("install");
        renameat_with(CWD, tmp.path(), CWD, &dir, RenameFlags::NOREPLACE).map_err(|e| {
            Error::Invalid(format!(
                "cannot create {}: {e}. For an existing run use tho status",
                dir.display()
            ))
        })?;
        let _ = tmp.keep();
        Ok(Frozen { out, dir, owner })
    }

    pub fn open(out: &Path, read_only: bool) -> Result<Self, Error> {
        let (out, dir) = paths(out)?;

        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(Error::Invalid(format!(
                "missing or invalid recovery directory {}",
                dir.display()
            )));
        }

        let guard = lock(&dir, read_only)?;
        let store = Self::load(out, dir, guard, read_only)?;

        #[cfg(test)]
        if read_only && store.journal.publication.is_none() {
            super::tests::checkpoint("pre-intent");
        }

        Ok(store)
    }

    pub fn reopen_for_inspection(&self) -> Result<Self, Error> {
        let fresh = Self::open(&self.out, true)?;

        // The database inode, registered run and frozen submission must
        // survive the gap between the two read-only transactions.
        if fresh.out != self.out
            || fresh.identity != self.identity
            || fresh.journal.run_id != self.journal.run_id
            || fresh.journal.managed.is_some() != self.journal.managed.is_some()
            || fresh.identity()? != self.identity()?
        {
            return Err(Error::Invalid("run changed during inspection".into()));
        }

        Ok(fresh)
    }

    fn load(
        out: PathBuf,
        dir: PathBuf,
        guard: Option<DirectoryLock>,
        read_only: bool,
    ) -> Result<Self, Error> {
        let active = guard.is_none();

        #[cfg(test)]
        if read_only {
            super::tests::checkpoint("snapshot");
        }

        // Check the source path before and after reading, even when SQLite
        // recovers a disposable copy. Publication can update the same inode.
        let database_identity = || {
            let meta = dir.join(DATABASE).symlink_metadata()?;

            if read_only && !meta.is_file() {
                return Err(Error::Invalid("invalid run database".into()));
            }

            Ok((meta.dev(), meta.ino()))
        };

        let source = read_only.then(database_identity).transpose()?;
        let (mut db, snapshot) = open_database(&dir, DATABASE, read_only, !active)?;
        // Acceptance adds two input rows. Never combine a pre-acceptance
        // journal with post-acceptance bytes during concurrent inspection.
        let tx = db.transaction()?;
        let schema: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;

        if !(LEGACY_SCHEMA..=i64::from(investigation::research::ADAPTIVE)).contains(&schema) {
            return Err(Error::Invalid(format!(
                "unsupported recovery schema {schema}"
            )));
        }

        let (bytes, checksum): (Vec<u8>, String) =
            tx.query_row("SELECT journal, sha256 FROM run WHERE id=1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;

        if digest(&bytes) != checksum {
            return Err(Error::Invalid("run journal checksum mismatch".into()));
        }

        let journal: Journal = serde_json::from_slice(&bytes)?;

        if schema != journal.schema() {
            return Err(Error::Invalid(format!(
                "unsupported recovery schema {schema} for this frozen definition"
            )));
        }

        if journal.destination != out.as_os_str().as_bytes() {
            return Err(Error::Invalid("recovery destination mismatch".into()));
        }

        let material = load_material(&tx, &journal)?;
        tx.commit()?;

        #[cfg(test)]
        if read_only && journal.publication.is_none() {
            super::tests::checkpoint("read-committed");
        }

        let identity = database_identity()?;

        if source.is_some_and(|before| before != identity) {
            return Err(Error::Invalid(
                "run database changed during inspection".into(),
            ));
        }

        Ok(Self {
            identity,
            out,
            dir,
            active,
            owner: if read_only { None } else { guard },
            _snapshot: snapshot,
            db,
            checksum,
            journal,
            material,
        })
    }
}

fn load_material(db: &Connection, journal: &Journal) -> Result<Material, Error> {
    let load = |role: &str, _: &str| {
        let data: Vec<u8> = db
            .query_row(
                "SELECT data FROM inputs WHERE name=? AND length(data)<=?",
                (role, FILE_LIMIT as i64),
                |r| r.get(0),
            )
            .map_err(|e| Error::Invalid(format!("cannot load frozen {role}: {e}")))?;

        if journal.input_sha256.get(role) != Some(&digest(&data)) {
            return Err(Error::Invalid(format!("frozen {role} checksum mismatch")));
        }

        Ok(data)
    };
    let material = if journal.assignment().is_some() && !worker::accepted(&journal.worker_attempts)
    {
        if !journal.completed.is_empty()
            || journal.pending.is_some()
            || journal.publication.is_some()
            || (journal.closed.is_some()
                && (journal.pending_worker().is_some()
                    || !matches!(journal.closed, Some(Status::Timeout | Status::Cancelled))))
        {
            return Err(Error::Invalid(
                "invalid state before candidate acceptance".into(),
            ));
        }

        Material::Awaiting(Checks::load(load)?)
    } else {
        Material::Ready(Experiment::from_files(load)?)
    };
    let count: i64 = db.query_row("SELECT count(*) FROM inputs", [], |r| r.get(0))?;

    if count != material.files().len() as i64 || count != journal.input_sha256.len() as i64 {
        return Err(Error::Invalid("unexpected input in frozen run".into()));
    }

    verify_journal(journal, &material)?;
    Ok(material)
}

fn verify_journal(journal: &Journal, material: &Material) -> Result<(), Error> {
    if let Some(plan) = &journal.plan {
        plan.verify(&journal.input_sha256)?;

        if journal.assignment().is_some() {
            if journal.managed.is_none() {
                return Err(Error::Invalid("unmanaged worker assignment".into()));
            }

            worker::verify(
                &journal.worker_attempts,
                plan,
                journal.deadline_ms,
                &journal.input_sha256,
            )?;
        }
    }

    if let Some(spec) = journal.investigation() {
        spec.validate(material.contract())?;
        journal.verify_schedule(None)?;

        if journal.managed.is_none() || journal.approved_plan_id != journal.plan_id() {
            return Err(Error::Invalid(
                "missing or mismatched investigation approval".into(),
            ));
        }
    } else if journal.approved_plan_id.is_some()
        || journal.selection.is_some()
        || journal.started_ms.is_some()
    {
        return Err(Error::Invalid("unexpected investigation state".into()));
    }

    let policy = journal
        .investigation()
        .and_then(|spec| spec.research.as_ref());

    if policy.is_some_and(|p| p.requires_binding()) != journal.research_binding_sha256.is_some()
        || journal.research_binding_sha256.as_ref().is_some_and(|id| {
            id.len() != 64
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    {
        return Err(Error::Invalid(
            "inconsistent research execution binding".into(),
        ));
    }

    if !investigation::research::Format::for_policy(policy).permits(
        journal.research.is_some(),
        journal.turns.len(),
        !journal.decisions.is_empty(),
        journal.synthesis.is_some(),
        journal.publication.is_some(),
    ) {
        return Err(Error::Invalid("unexpected research attempt".into()));
    }

    if journal.assignment().is_none() && !journal.worker_attempts.is_empty() {
        return Err(Error::Invalid("unexpected worker attempts".into()));
    }

    if let Some(approved) = &journal.approved_candidate_sha256 {
        if !journal.requires_review() || journal.input_sha256.get("candidate") != Some(approved) {
            return Err(Error::Invalid(
                "candidate approval disagrees with frozen input".into(),
            ));
        }
    } else if journal.requires_review()
        && matches!(material, Material::Ready(_))
        && (journal.managed == Some(Managed::Open)
            || journal.pending.is_some()
            || !journal.completed.is_empty())
    {
        return Err(Error::Invalid("missing candidate approval".into()));
    }

    if journal.completed.len() > journal.plan.as_ref().map_or(5, |p| p.effective.steps.len())
        || journal
            .completed
            .iter()
            .any(|c| c.capture.stdout.len() > LIMIT || c.capture.stderr.len() > LIMIT)
    {
        return Err(Error::Invalid("invalid recovery capture limits".into()));
    }

    if policy.is_some() {
        Review::journal(journal, material.contract())?;
    }

    Ok(())
}

impl Store {
    pub fn experiment(&self) -> Result<&Experiment, Error> {
        match &self.material {
            Material::Ready(experiment) => Ok(experiment),
            Material::Awaiting(_) => Err(Error::Invalid("candidate pending".into())),
        }
    }

    // An open SQLite handle and directory lock follow the old inode if a
    // directory is moved. Never dispatch, publish or control its replacement.
    pub fn verify_owner(&self) -> Result<(), Error> {
        let held = self
            .owner
            .as_ref()
            .ok_or_else(|| Error::Invalid("no execution owner".into()))?
            .0
            .metadata()?;
        let dir = self.dir.symlink_metadata()?;
        let db = self.dir.join(DATABASE).symlink_metadata()?;

        if !dir.is_dir()
            || (held.dev(), held.ino()) != (dir.dev(), dir.ino())
            || !db.is_file()
            || self.identity != (db.dev(), db.ino())
            || self.dir.canonicalize()? != self.dir
        {
            return Err(Error::Invalid("recovery state moved or replaced".into()));
        }

        Ok(())
    }

    pub fn identity(&self) -> Result<String, Error> {
        self.material.identity(self.journal.plan.as_ref())
    }

    pub fn remaining(&self) -> Result<Duration, Error> {
        let left = Duration::from_millis(self.journal.deadline_ms.saturating_sub(now_ms()?));

        if left > self.journal.budget() {
            return Err(Error::Invalid("system clock precedes run start".into()));
        }

        Ok(left)
    }

    // Compare-and-swap the entire prefix, including outstanding identity. A
    // stale writer cannot roll back a completion or charge elapsed time twice.
    pub fn save(&mut self) -> Result<(), Error> {
        self.checksum = Self::update(&self.db, &self.journal, &self.checksum)?;
        Ok(())
    }

    fn commit(&mut self, next: Journal) -> Result<(), Error> {
        let checksum = Self::update(&self.db, &next, &self.checksum)?;
        self.checksum = checksum;
        self.journal = next;
        Ok(())
    }

    fn update(db: &Connection, journal: &Journal, previous: &str) -> Result<String, Error> {
        let bytes = serde_json::to_vec(journal)?;
        let checksum = digest(&bytes);

        if db.execute(
            "UPDATE run SET journal=?, sha256=? WHERE id=1 AND sha256=?",
            params![bytes, checksum, previous],
        )? != 1
        {
            return Err(Error::Invalid("stale run state".into()));
        }

        Ok(checksum)
    }

    pub fn begin_worker(&mut self, owner: &str, retry: Option<&str>) -> Result<String, Error> {
        self.verify_owner()?;
        let j = &self.journal;
        let started_ms = now_ms()?;

        if !matches!(self.material, Material::Awaiting(_))
            || j.managed != Some(Managed::Open)
            || j.outstanding()
            || j.closed.is_some()
            || j.worker_failed()
            || j.assignment()
                .is_none_or(|a| j.worker_attempts.len() >= a.max_attempts)
            || j.retry_id() != retry
            || started_ms >= j.deadline_ms
        {
            return Err(Error::Invalid("worker attempt not authorized".into()));
        }

        let id = random_id(&self.db)?;
        self.journal.worker_attempts.push(worker::Attempt {
            id: id.clone(),
            owner: owner.into(),
            started_ms,
            observation: worker::Observation::default(),
            completion: None,
        });
        self.save()?;
        Ok(id)
    }

    // The owner never commits an accepted event without the corresponding
    // bytes. Reopen the staged rows under the same transaction and verify
    // the event, claim, hashes and input set before exposing an Experiment.
    pub fn complete_worker(
        &mut self,
        owner: &str,
        id: &str,
        elapsed: Duration,
        capture: &Capture,
        observation: &worker::Observation,
        result: Result<worker::Answer, worker::Disposition>,
    ) -> Result<(), Error> {
        self.verify_owner()?;
        let mut next = self.journal.clone();
        let requires_review = next.requires_review();
        let attempt = next
            .worker_attempts
            .last_mut()
            .filter(|a| a.owner == owner && a.id == id && a.completion.is_none())
            .ok_or_else(|| Error::Invalid("stale or duplicate worker completion".into()))?;
        let elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        // The wall clock and the monotonic attempt timer can disagree by
        // rounding or a clock step. `worker::verify` charges the recorded
        // elapsed time from the recorded start, so judge expiry the same way.
        let overran = attempt.started_ms.saturating_add(elapsed_ms) > next.deadline_ms;
        let tx = self.db.transaction()?;
        let mut disposition = if next.managed == Some(Managed::Cancelled)
            || capture.status == Status::Cancelled
        {
            next.closed = Some(Status::Cancelled);
            worker::Disposition::Failed("worker cancelled".into())
        } else if overran || now_ms()? >= next.deadline_ms || capture.status == Status::Timeout {
            next.closed = Some(Status::Timeout);
            worker::Disposition::Failed("worker deadline expired".into())
        } else {
            match result {
                Ok(answer) => {
                    for (name, bytes) in [
                        ("submission.json", answer.submission),
                        ("candidate", answer.candidate),
                    ] {
                        tx.execute("INSERT INTO inputs VALUES (?,?)", (name, &bytes))?;
                        next.input_sha256.insert(name.into(), digest(&bytes));
                    }

                    #[cfg(test)]
                    super::tests::checkpoint("worker-transaction");
                    worker::Disposition::Accepted
                }
                Err(reason) => reason,
            }
        };

        // Staging the file can consume the last of the budget. The same
        // transaction can still close admission without installing bytes.
        if disposition == worker::Disposition::Accepted && now_ms()? >= next.deadline_ms {
            tx.execute(
                "DELETE FROM inputs WHERE name IN ('candidate','submission.json')",
                [],
            )?;
            next.input_sha256.remove("candidate");
            next.input_sha256.remove("submission.json");
            next.closed = Some(Status::Timeout);
            disposition = worker::Disposition::Failed("worker deadline expired".into());
        }

        // Commit the pause with the bytes. A crash here must never turn
        // generation authority into permission to execute local code.
        if requires_review && disposition == worker::Disposition::Accepted {
            next.managed = Some(Managed::Paused);
        }

        attempt.observation = observation.clone();
        attempt.completion = Some(worker::Completion {
            elapsed_ms,
            status: capture.status.clone(),
            stdout: capture.stdout.clone().into(),
            stderr: capture.stderr.clone().into(),
            disposition,
        });
        let material = load_material(&tx, &next)?;
        let checksum = Self::update(&tx, &next, &self.checksum)?;
        tx.commit()?;
        self.checksum = checksum;
        self.journal = next;
        self.material = material;
        Ok(())
    }

    pub fn begin(&mut self, step: Step) -> Result<String, Error> {
        self.experiment()?;

        if self.journal.investigation().is_some() {
            self.verify_owner()?;
            let review = Review::journal(&self.journal, self.material.contract())?;

            if self.journal.managed != Some(Managed::Open)
                || self.journal.approved_plan_id != self.journal.plan_id()
                || review.required() != Some(step)
            {
                return Err(Error::Invalid("investigation step not authorized".into()));
            }
        }

        if self.journal.requires_review()
            && self
                .journal
                .approved_candidate_sha256
                .as_ref()
                .is_none_or(|approved| self.journal.input_sha256.get("candidate") != Some(approved))
        {
            return Err(Error::Invalid(
                "candidate execution has not been authorized".into(),
            ));
        }

        let id = random_id(&self.db)?;

        if matches!(
            self.journal.managed,
            Some(Managed::Paused | Managed::Cancelled)
        ) || self.journal.pending.is_some()
            || self.journal.publication.is_some()
            || self.journal.closed.is_some()
        {
            return Err(Error::Invalid("run cannot admit an attempt".into()));
        }

        let started_ms = now_ms()?;

        if self.journal.investigation().is_some() {
            if started_ms >= self.journal.deadline_ms {
                return Err(Error::DeadlineExpired);
            }

            self.journal.verify_schedule(Some((step, started_ms)))?;
        }

        self.journal.pending = Some(Intent {
            id: id.clone(),
            step,
            command: step.command().map(str::to_owned),
            started_ms,
        });
        self.save()?;
        Ok(id)
    }

    pub fn complete(&mut self, id: &str, elapsed: Duration, capture: Capture) -> Result<(), Error> {
        let intent = self
            .journal
            .pending
            .take_if(|i| i.id == id)
            .ok_or_else(|| Error::Invalid("stale or duplicate completion".into()))?;
        let choose = intent.step == Step::Candidate
            && self
                .journal
                .investigation()
                .is_some_and(|spec| spec.research.is_none());
        self.journal.completed.push(Completed {
            intent,
            elapsed_ms: elapsed.as_millis() as u64,
            capture,
        });

        if choose {
            // Commit the decision together with its parent. After a crash
            // there is no gap in which a second choice could be substituted.
            self.journal.selection =
                Review::choices(&self.journal, self.material.contract())?.selection;
        }

        self.save()
    }
}

#[cfg(test)]
#[test]
fn duplicate_descriptor_cannot_extend_a_snapshot_or_ownership() {
    let dir = tempfile::tempdir().unwrap();
    for read_only in [true, false] {
        let guard = lock(dir.path(), read_only).unwrap().unwrap();
        let inherited = guard.0.try_clone().unwrap();
        drop(guard);
        let _writer = lock(dir.path(), false).unwrap().unwrap();
        drop(inherited);
    }
}
