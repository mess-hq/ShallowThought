//! One private database per destination. The complete, bounded attempt log
//! fits in one checksummed row. This also protects the *end* of the prefix:
//! losing the last intent must never look like permission to launch again.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File, TryLockError};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, params};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::{Deserialize, Serialize};

use super::bundle::{self, FILE_LIMIT, digest};
use super::process::{LIMIT, Status};
use super::{BUDGET, Capture, Error, Experiment, Step};

const SCHEMA: i64 = 1;
const DATABASE: &str = "run.sqlite3";

pub(super) fn now_ms() -> Result<u64, Error> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Invalid("invalid system clock".into()))?
        .as_millis() as u64)
}

#[derive(Serialize, Deserialize)]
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
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub run_id: String,
    destination: Vec<u8>,
    pub build: String,
    pub context: String,
    pub deadline_ms: u64,
    input_sha256: BTreeMap<String, String>,
    pub completed: Vec<Completed>,
    pub pending: Option<Intent>,
    pub publication: Option<Publication>,
    pub closed: Option<Status>,
}

pub(super) struct Store {
    pub out: PathBuf,
    pub dir: PathBuf,
    pub active: bool,
    db: Connection,
    _snapshot: Option<tempfile::TempDir>,
    // An advisory lock spans execution, never a SQLite transaction. The
    // descriptor is close-on-exec. Losing the lock says nothing about a child.
    _owner: Option<DirectoryLock>,
    checksum: String,
    pub journal: Journal,
    pub experiment: Experiment,
}

fn paths(out: &Path) -> Result<(PathBuf, PathBuf), Error> {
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
    let reason = if shared.is_some() {
        "could not acquire exclusive access. Resume after inspection finishes"
    } else {
        "another owner is advancing this run"
    };
    Err(Error::Invalid(reason.into()))
}

fn random_id(db: &Connection) -> Result<String, Error> {
    Ok(db.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?)
}

impl Store {
    pub fn create(
        submission: &Path,
        out: &Path,
        build: &str,
        context: impl FnOnce() -> std::io::Result<String>,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        let deadline_ms = now_ms()? + BUDGET.as_millis() as u64;
        let (out, dir) = paths(out)?;
        bundle::check_destination(&out)?;
        if dir.try_exists()? {
            return Err(Error::Invalid(
                "run already exists. Use tho status on the intended destination".into(),
            ));
        }
        let experiment = Experiment::load(submission, false)?;
        // No partial run is discoverable and a competing start cannot replace
        // an earlier one. Close SQLite before moving the initialized directory.
        let tmp = super::private_dir(bundle::parent(&out))?;
        let owner = lock(tmp.path(), false)?;
        let mut db = Connection::open(tmp.path().join(DATABASE))?;
        let cancelled = cancel.load(Ordering::Relaxed);
        let journal = Journal {
            run_id: random_id(&db)?,
            destination: out.as_os_str().as_bytes().to_vec(),
            build: build.to_owned(),
            context: if cancelled { String::new() } else { context()? },
            deadline_ms,
            input_sha256: experiment.inputs.digests(),
            completed: vec![],
            pending: None,
            publication: None,
            closed: cancelled.then_some(Status::Cancelled),
        };
        let bytes = serde_json::to_vec(&journal)?;
        let tx = db.transaction()?;
        tx.pragma_update(None, "user_version", SCHEMA)?;
        tx.execute_batch("CREATE TABLE inputs(name TEXT PRIMARY KEY, data BLOB NOT NULL) STRICT;
            CREATE TABLE run(id INTEGER PRIMARY KEY CHECK(id=1), journal BLOB NOT NULL, sha256 TEXT NOT NULL) STRICT;")?;
        for (name, data) in experiment.inputs.files() {
            tx.execute("INSERT INTO inputs VALUES (?,?)", (name, data))?;
        }
        tx.execute("INSERT INTO run VALUES (1,?,?)", (&bytes, digest(&bytes)))?;
        tx.commit()?;
        drop(db);
        renameat_with(CWD, tmp.path(), CWD, &dir, RenameFlags::NOREPLACE).map_err(|e| {
            Error::Invalid(format!(
                "cannot create {}: {e}. For an existing run use tho status",
                dir.display()
            ))
        })?;
        let _ = tmp.keep();
        Self::load(out, dir, owner, false)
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
        // SQLite cannot read through a hot rollback journal without writing.
        // With a shared lock held, both files are stable. Recover a disposable
        // copy for inspection only, leaving even the journal untouched.
        let rollback = format!("{DATABASE}-journal");
        let snapshot = if read_only && !active && dir.join(&rollback).try_exists()? {
            // SQLite NOFOLLOW also checks the parents (e.g. macOS /var).
            let tmp = super::private_dir(&std::env::temp_dir().canonicalize()?)?;
            for name in [DATABASE, &rollback] {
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
        let root = snapshot.as_ref().map_or(dir.as_path(), |t| t.path());
        let db = Connection::open_with_flags(
            root.join(DATABASE),
            access | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let schema: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if schema != SCHEMA {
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
        if journal.completed.len() > 5
            || journal
                .completed
                .iter()
                .any(|c| c.capture.stdout.len() > LIMIT || c.capture.stderr.len() > LIMIT)
        {
            return Err(Error::Invalid("invalid recovery capture limits".into()));
        }
        Ok(Self {
            out,
            dir,
            active,
            _owner: if read_only { None } else { guard },
            _snapshot: snapshot,
            db,
            checksum,
            journal,
            experiment,
        })
    }

    pub fn remaining(&self) -> Result<Duration, Error> {
        let left = Duration::from_millis(self.journal.deadline_ms.saturating_sub(now_ms()?));
        if left > BUDGET {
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
        if self.journal.pending.is_some()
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
