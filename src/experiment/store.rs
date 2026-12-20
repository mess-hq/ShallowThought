//! One private database per destination. The complete, bounded attempt log
//! fits in one checksummed row. This also protects the *end* of the prefix:
//! losing the last intent must never look like permission to launch again.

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

use super::bundle::{self, FILE_LIMIT, digest};
use super::plan::{self, Plan};
use super::process::{LIMIT, Status};
use super::{Capture, Error, Experiment, Source, Step};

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

#[derive(Serialize, Deserialize)]
pub(super) struct Completed {
    pub intent: Intent,
    pub elapsed_ms: u64,
    pub capture: Capture,
}

#[derive(Serialize, Deserialize)]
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub managed: Option<Managed>,
    destination: Vec<u8>,
    pub build: String,
    pub context: String,
    pub deadline_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    input_sha256: BTreeMap<String, String>,
    pub completed: Vec<Completed>,
    pub pending: Option<Intent>,
    pub publication: Option<Publication>,
    pub closed: Option<Status>,
}

impl Journal {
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
    pub experiment: Experiment,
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

struct DirectoryLock(File);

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
        submission: &Source,
        out: &Path,
        build: &str,
        context: impl FnOnce() -> std::io::Result<String>,
        cancel: &AtomicBool,
        managed: Option<(&str, &str)>,
    ) -> Result<Frozen, Error> {
        let started_ms = now_ms()?;
        let (out, dir) = paths(out)?;
        bundle::check_destination(&out)?;
        if dir.try_exists()? {
            return Err(Error::Invalid(
                "run already exists. Use tho status on the intended destination".into(),
            ));
        }
        let (experiment, plan) = submission.resolve()?;
        let deadline_ms = started_ms + plan::budget(plan.as_ref()).as_millis() as u64;
        if let Some((_, expected)) = managed
            && experiment.inputs.identity(plan.as_ref())? != expected
        {
            return Err(Error::Invalid(
                "submission changed before acceptance. Inspect the inputs".into(),
            ));
        }
        // No partial run is discoverable and a competing start cannot replace
        // an earlier one. Close SQLite before moving the initialized directory.
        let tmp = super::private_dir(bundle::parent(&out))?;
        let owner = lock(tmp.path(), false)?;
        let mut db = Connection::open(tmp.path().join(DATABASE))?;
        let cancelled = cancel.load(Ordering::Relaxed);
        let journal = Journal {
            run_id: match managed {
                Some((id, _)) => id.to_owned(),
                None => random_id(&db)?,
            },
            managed: managed.map(|_| Managed::Open),
            destination: out.as_os_str().as_bytes().to_vec(),
            build: build.to_owned(),
            context: if cancelled { String::new() } else { context()? },
            deadline_ms,
            plan,
            input_sha256: experiment.inputs.digests(),
            completed: vec![],
            pending: None,
            publication: None,
            closed: cancelled.then_some(Status::Cancelled),
        };
        let bytes = serde_json::to_vec(&journal)?;
        let tx = db.transaction()?;
        // Older owners must not silently recover a named run with the
        // legacy five-minute budget or publish it without its plan.
        let schema = if journal.plan.is_some() {
            NAMED_SCHEMA
        } else {
            LEGACY_SCHEMA
        };
        tx.pragma_update(None, "user_version", schema)?;
        tx.execute_batch("CREATE TABLE inputs(name TEXT PRIMARY KEY, data BLOB NOT NULL) STRICT;
            CREATE TABLE run(id INTEGER PRIMARY KEY CHECK(id=1), journal BLOB NOT NULL, sha256 TEXT NOT NULL) STRICT;")?;
        for (name, data) in experiment.inputs.files() {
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
        Self::load(out, dir, guard, read_only)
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
        let (db, snapshot) = open_database(&dir, DATABASE, read_only, !active)?;
        let schema: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if !matches!(schema, LEGACY_SCHEMA | NAMED_SCHEMA) {
            return Err(Error::Invalid(format!(
                "unsupported recovery schema {schema}"
            )));
        }
        let (bytes, checksum): (Vec<u8>, String) =
            db.query_row("SELECT journal, sha256 FROM run WHERE id=1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        if digest(&bytes) != checksum {
            return Err(Error::Invalid("run journal checksum mismatch".into()));
        }
        let journal: Journal = serde_json::from_slice(&bytes)?;
        if (schema == NAMED_SCHEMA) != journal.plan.is_some() {
            return Err(Error::Invalid(format!(
                "unsupported recovery schema {schema} for this frozen definition"
            )));
        }
        if journal.destination != out.as_os_str().as_bytes() {
            return Err(Error::Invalid("recovery destination mismatch".into()));
        }
        let experiment = Experiment::from_files(|role, _| {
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
        })?;
        let count: i64 = db.query_row("SELECT count(*) FROM inputs", [], |r| r.get(0))?;
        if count != experiment.inputs.files().len() as i64
            || count != journal.input_sha256.len() as i64
        {
            return Err(Error::Invalid("unexpected input in frozen run".into()));
        }
        if let Some(plan) = &journal.plan {
            plan.verify(&journal.input_sha256)?;
        }
        if journal.completed.len() > 5
            || journal
                .completed
                .iter()
                .any(|c| c.capture.stdout.len() > LIMIT || c.capture.stderr.len() > LIMIT)
        {
            return Err(Error::Invalid("invalid recovery capture limits".into()));
        }
        let meta = dir.join(DATABASE).symlink_metadata()?;
        Ok(Self {
            identity: (meta.dev(), meta.ino()),
            out,
            dir,
            active,
            owner: if read_only { None } else { guard },
            _snapshot: snapshot,
            db,
            checksum,
            journal,
            experiment,
        })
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
        self.experiment.inputs.identity(self.journal.plan.as_ref())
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
        let bytes = serde_json::to_vec(&self.journal)?;
        let checksum = digest(&bytes);
        if self.db.execute(
            "UPDATE run SET journal=?, sha256=? WHERE id=1 AND sha256=?",
            params![bytes, checksum, self.checksum],
        )? != 1
        {
            return Err(Error::Invalid("stale run state".into()));
        }
        self.checksum = checksum;
        Ok(())
    }

    pub fn begin(&mut self, step: Step) -> Result<String, Error> {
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
        self.journal.pending = Some(Intent {
            id: id.clone(),
            step,
            command: step.command().map(str::to_owned),
            started_ms: now_ms()?,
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
        self.journal.completed.push(Completed {
            intent,
            elapsed_ms: elapsed.as_millis() as u64,
            capture,
        });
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
