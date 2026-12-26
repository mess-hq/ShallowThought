//! One private rehearsal slot. A directory lock dies with the owner. The
//! slot, all reservations and every accepted prefix outlive that lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use super::history::{Check, Fact, History};
use super::*;
use crate::experiment::{escape::diagnostic, store::open_database};

pub(super) const NAME: &str = "rehearsal.sqlite3";

/// Each claim has one owner, identified by its position in the chain.
/// The separate tip also protects the end, including the last intent.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct Tip {
    number: i64,
    sha: String,
    attempt: Option<String>,
}

impl Tip {
    fn scan(&mut self, db: &Transaction<'_>, history: &mut History) -> Result<()> {
        let mut query = db.prepare("SELECT number,body,sha FROM facts ORDER BY number")?;
        let mut rows = query.query([])?;

        while let Some(row) = rows.next()? {
            self.extend(row, history)?;
        }

        Ok(())
    }

    fn extend(&mut self, row: &rusqlite::Row<'_>, history: &mut History) -> Result<()> {
        let body: Vec<u8> = row.get(1)?;
        let fact = serde_json::from_slice(&body)?;
        let next = self.next(&body, &fact);

        if row.get::<_, i64>(0)? != next.number || row.get::<_, String>(2)? != next.sha {
            return Err(Error::Damaged);
        }

        history.apply(next.number, fact)?;
        *self = next;
        Ok(())
    }

    fn next(&self, body: &[u8], fact: &Fact) -> Self {
        let attempt = match fact {
            Fact::Claim { .. } => None,
            Fact::Dispatch(id) => Some(id.clone()),
            _ => self.attempt.clone(),
        };

        Self {
            number: self.number + 1,
            sha: digest(&[self.sha.as_bytes(), body].concat()),
            attempt,
        }
    }
}

pub(super) struct Snapshot {
    pub tip: Tip,
    pub history: History,
    pub damaged: bool,
    hint: Option<String>,
}

impl Snapshot {
    pub fn inspect(dir: &Path) -> Result<Self> {
        // Even a read-only transaction could block the owner's next commit.
        // Hold a shared lock throughout inspection. If an interrupted write
        // left a hot rollback journal, recover only a disposable copy.
        let _guard = DirectoryLock::acquire(dir, false)?;
        let (mut db, _copy) =
            open_database(&dir.canonicalize()?, NAME, true, true).map_err(|_| Error::Damaged)?;
        let tx = db.transaction()?;
        Self::read(&tx)
    }

    pub fn current(&self) -> Option<&Check> {
        self.history.checks.last()
    }

    /// An incomplete attempt in the verified prefix and a later slot hint
    /// can both be relevant. Never treat a damaged suffix as proof of absence.
    pub fn trace(&self) -> String {
        let mut lines = self
            .current()
            .map(|check| self.describe(check))
            .unwrap_or_default();

        if let (true, Some(id)) = (self.damaged, &self.hint) {
            lines.push(format!("Unverified slot · {}", diagnostic(id, 128)));
        }

        if self.damaged {
            lines.push("Journal damaged · new work blocked · simulated".into());
        } else if self.current().is_some_and(|check| check.cleared) {
            lines.push("Cleanup independently confirmed · IDs remain spent · simulated".into());
        } else if let Some(check) = self.current().filter(|check| check.held()) {
            let reason = match (check.disposal, check.cleanup) {
                (Some(Disposal::Failed), Some(true)) => "Artifact disposal failed",
                (Some(Disposal::Failed), _) => "Artifact disposal failed · Cleanup unconfirmed",
                _ => "Cleanup unconfirmed",
            };

            lines.push(format!("{reason} · new work blocked · simulated"));
        }

        lines.join("\n")
    }

    fn describe(&self, check: &Check) -> Vec<String> {
        let absent = if self.damaged {
            "unknown · journal damaged"
        } else {
            "never started"
        };

        let mut lines = vec![];

        for (i, id) in check.ids.iter().enumerate() {
            let state = check.observed(i).unwrap_or(absent);
            lines.push(format!("{} · {state}", diagnostic(id, 128)));
        }

        if let Some((_, decision)) = &check.bundle {
            lines.push(screen(decision));
        }

        lines
    }

    pub fn read(db: &Transaction<'_>) -> Result<Self> {
        // A missing or unreadable slot is damage. The independent prefix
        // is still worth checking, even though nobody can extend it.
        let slot = db
            .query_row(
                "SELECT number,sha,attempt FROM slot WHERE singleton=1",
                [],
                |row| {
                    Ok(Tip {
                        number: row.get(0)?,
                        sha: row.get(1)?,
                        attempt: row.get(2)?,
                    })
                },
            )
            .ok();
        let mut history = History::default();
        let mut tip = Tip::default();
        // Conversely, a surviving slot can still name the last dispatch
        // when even the facts table is unavailable.
        let damaged = tip.scan(db, &mut history).is_err();
        let mode: String = db.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        Ok(Self {
            damaged: damaged || slot.as_ref() != Some(&tip) || mode != "delete",
            hint: slot.and_then(|s| s.attempt),
            history,
            tip,
        })
    }
}

/// Controlled observations only. Neither a PID nor a directory name is
/// evidence that the original group and files have gone away.
pub(super) enum SimulatedCleanup {
    UnknownIdentity,
    ReusedGroup,
    FilesRemain,
    Confirmed,
}

struct DirectoryLock(File);

impl DirectoryLock {
    fn acquire(dir: &Path, exclusive: bool) -> Result<Self> {
        let lock = File::open(dir)?;

        let held = if exclusive {
            lock.try_lock()
        } else {
            lock.try_lock_shared()
        };

        match held {
            Ok(()) => Ok(Self(lock)),
            Err(TryLockError::WouldBlock) => Err(Error::Held),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // As in the experiment store, an unrelated fork may still have a
        // duplicate until exec. Release explicitly on ordinary returns.
        let _ = self.0.unlock();
    }
}

pub(super) struct Writer {
    db: Connection,
    _lock: DirectoryLock,
    version: i64,
    snapshot: Snapshot,
    // Never reconstructed. The next writer can account, never finish.
    mine: Option<i64>,
}

impl Writer {
    pub fn open(dir: &Path) -> Result<Self> {
        let lock = DirectoryLock::acquire(dir, true)?;
        let mut db = connect(dir)?;
        let version = data_version(&db)?;
        let snapshot = Snapshot::read(&db.transaction()?)?;

        if snapshot.damaged {
            return Err(Error::Damaged);
        }

        Ok(Self {
            _lock: lock,
            db,
            version,
            snapshot,
            mine: None,
        })
    }

    pub fn claim(&mut self, manifest: String, home: Vec<u8>, deadline_ms: u64) -> Result<i64> {
        self.append(Fact::Claim {
            manifest,
            home,
            deadline_ms,
        })?;
        let owner = self.snapshot.tip.number;
        self.mine = Some(owner);
        Ok(owner)
    }

    pub fn checkpoint(&mut self, owner: i64, fact: Fact) -> Result<()> {
        if self.mine != Some(owner) || matches!(fact, Fact::Claim { .. } | Fact::SimulatedClear) {
            return Err(Error::Lost);
        }

        self.append(fact)
    }

    pub fn reconcile(&mut self, seen: &Tip, observation: SimulatedCleanup) -> Result<()> {
        let check = self.snapshot.current().ok_or(Error::Lost)?;

        if self.mine.is_some() || !matches!(observation, SimulatedCleanup::Confirmed) {
            return Err(Error::Held);
        }

        let clear = Fact::SimulatedClear;

        if check.cleared && seen.next(&serde_json::to_vec(&clear)?, &clear) == self.snapshot.tip {
            return Ok(());
        }

        if seen != &self.snapshot.tip || !check.held() {
            return Err(Error::Lost);
        }

        self.append(clear)
    }

    // A failed write poisons this writer. In particular, Started needs one
    // small insert and a conditional head advance, never a scan or a retry.
    fn append(&mut self, fact: Fact) -> Result<()> {
        if self.snapshot.damaged {
            return Err(Error::Damaged);
        }

        self.snapshot.damaged = true;
        let tip = &self.snapshot.tip;
        let body = serde_json::to_vec(&fact)?;
        let next = tip.next(&body, &fact);
        self.snapshot.history.apply(next.number, fact)?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;

        if data_version(&tx)? != self.version {
            return Err(Error::Damaged);
        }

        let changed = tx.execute(
            "UPDATE slot SET number=?,sha=?,attempt=?
             WHERE singleton=1 AND number=? AND sha=? AND attempt IS ?",
            (
                next.number,
                &next.sha,
                &next.attempt,
                tip.number,
                &tip.sha,
                &tip.attempt,
            ),
        )?;

        if changed != 1 {
            return Err(Error::Damaged);
        }

        let added = tx.execute(
            "INSERT INTO facts VALUES(?,?,?)",
            (next.number, body, &next.sha),
        )?;

        if added != 1 {
            return Err(Error::Damaged);
        }

        tx.commit()?;
        self.snapshot.tip = next;
        self.snapshot.damaged = false;
        Ok(())
    }
}

// Compare on one connection only. Under the directory lock any outside
// commit invalidates the verified history, including edits below the tip.
fn data_version(db: &Connection) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, "data_version", |row| row.get(0))
}

/// Bootstrap is separate. Losing the file or the singleton cannot turn a
/// reopening into a first assignment.
pub(super) fn create(dir: &Path) -> Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(dir.join(NAME))?;
    let db = connect(dir)?;
    // Every committed reservation and checkpoint belongs in the primary
    // file. Losing a WAL must never reveal an earlier, apparently free slot.
    db.execute_batch(
        "PRAGMA journal_mode=DELETE;
         BEGIN IMMEDIATE;
         CREATE TABLE slot (
             singleton INTEGER PRIMARY KEY CHECK(singleton=1),
             number INTEGER NOT NULL, sha TEXT NOT NULL, attempt TEXT
         ) STRICT;
         INSERT INTO slot VALUES(1, 0, '', NULL);
         CREATE TABLE facts (
             number INTEGER PRIMARY KEY, body BLOB NOT NULL, sha TEXT NOT NULL
         ) STRICT;
         COMMIT;",
    )?;
    Ok(())
}

fn connect(dir: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(dir.canonicalize()?.join(NAME), flags)?;
    // A conflicting writer must cause cancellation at Started immediately.
    db.busy_timeout(Duration::ZERO)?;
    db.pragma_update(None, "synchronous", "FULL")?;
    Ok(db)
}

#[test]
fn a_concurrent_spawn_cannot_prolong_a_released_lock() {
    let root = new_slot();
    let writer = Writer::open(root.path()).unwrap();
    // As if another thread had forked and not reached exec yet.
    let duplicate = writer._lock.0.try_clone().unwrap();
    drop(writer);
    let next = Writer::open(root.path()).unwrap();
    drop((next, duplicate));
}
