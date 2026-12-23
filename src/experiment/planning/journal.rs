//! A short transaction on the draft database linearizes admission with
//! edits. No SQLite transaction spans provider execution or user input.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{
    Drafts, Error, Submission, digest, invalid,
    record::{Record, Stop, damaged},
};
use crate::experiment::{session::drafts, store::now_ms};

const LIMIT: usize = 1024 * 1024;
const COLUMNS: &str = "id, draft, number, held, sha256, length(body), substr(body,1,1048576)";

/// A reader keeps working without the service, operator or checkout.
pub(in crate::experiment) struct History {
    pub(super) record: Record,
    pub(super) sha256: String,
    pub(super) offline: bool,
    pub(super) current: bool,
}

impl History {
    pub fn load(home: &Path, draft: &str, number: Option<i64>) -> Result<Option<Self>, Error> {
        let db = open(home)?;

        if !exists(&db)? {
            return Ok(None);
        }

        let Some((record, sha256)) = fetch(&db, Some(draft), number)? else {
            return Ok(None);
        };
        // The draft on a long-lived terminal can itself be out of date.
        let current = drafts::read(&db, draft)?.is_some_and(|d| record.inputs.matches(&d));
        let offline = record.held() && owner_absent(home)?;
        Ok(Some(Self {
            record,
            sha256,
            offline,
            current,
        }))
    }

    pub fn cancellable(&self) -> Option<&str> {
        (self.record.held() && !self.offline && self.record.stop.is_none())
            .then_some(&self.record.inputs.id)
    }
}

fn owner_absent(home: &Path) -> Result<bool, Error> {
    match File::open(home)?.try_lock_shared() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

pub(super) struct Journal {
    pub record: Record,
    home: PathBuf,
    sha256: String,
}

impl Journal {
    pub fn admit(
        home: &Path,
        submission: &Submission,
        owner: &str,
        build: &str,
    ) -> Result<Self, Error> {
        let mut db = open(home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let inputs = &submission.inputs;
        let current = drafts::read(&tx, &inputs.draft_id)?.ok_or_else(damaged)?;

        if !inputs.matches(&current) {
            return Err(invalid(
                "draft changed. Load the newer revision and preview again",
            ));
        }

        if inputs.number != next(&tx, &inputs.draft_id)? {
            return Err(invalid(
                "another request was saved. Inspect it before planning again",
            ));
        }

        submission.check(home)?;
        drafts::prepare(&tx)?;

        if fetch(&tx, None, None)?.is_some() {
            return Err(invalid(
                "a planning attempt is unaccounted for. Do not retry",
            ));
        }

        let record = Record::new(submission, owner, build, now_ms()?);
        let (bytes, sha256) = encode(&record)?;
        tx.execute(
            "INSERT INTO proposals(id,draft,number,held,sha256,body) VALUES(?,?,?,1,?,?)",
            (&inputs.id, &inputs.draft_id, inputs.number, &sha256, bytes),
        )?;
        tx.commit()?;
        Ok(Self {
            record,
            home: home.into(),
            sha256,
        })
    }

    /// Compare the previous bytes as well as the identity. A stale owner
    /// cannot replace a newer checkpoint or change a sealed revision.
    pub fn save(&mut self) -> Result<(), Error> {
        let (bytes, sha256) = encode(&self.record)?;
        let mut db = open(&self.home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some((previous, old_hash)) = fetch(&tx, None, None)? else {
            return Err(damaged());
        };

        if old_hash != self.sha256
            || previous.stop == Some(Stop::Uncertain)
            || previous.inputs.id != self.record.inputs.id
        {
            return Err(damaged());
        }

        let changed = tx.execute(
            "UPDATE proposals SET body=?, sha256=?, held=? WHERE id=? AND held=1 AND sha256=?",
            (
                bytes,
                &sha256,
                self.record.held(),
                &self.record.inputs.id,
                &self.sha256,
            ),
        )?;

        if changed != 1 {
            return Err(damaged());
        }

        tx.commit()?;
        self.sha256 = sha256;
        Ok(())
    }
}

/// Called only under the exclusive home lock, with no planning thread.
/// Losing an intent is different from stopping between two settled calls.
pub(in crate::experiment) fn reconcile(home: &Path) -> Result<bool, Error> {
    let Some(db) = Drafts::new(home.into()).history()? else {
        return Ok(false);
    };

    if !exists(&db)? {
        return Ok(false);
    }

    let Some((record, sha256)) = fetch(&db, None, None)? else {
        return Ok(false);
    };

    if record.stop == Some(Stop::Uncertain) {
        return Ok(true);
    }

    let mut journal = Journal {
        record,
        home: home.into(),
        sha256,
    };
    let outcome = journal.record.interrupted();
    journal.record.stop = Some(outcome);
    journal.save()?;
    Ok(outcome == Stop::Uncertain)
}

/// The whole schema of this journal. The draft upgrade calls it inside its
/// own transaction, so a draft and its proposals appear together.
pub(in crate::experiment) fn migrate(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE proposals(
            id TEXT PRIMARY KEY, draft TEXT NOT NULL, number INTEGER NOT NULL,
            held INTEGER NOT NULL CHECK(held IN (0,1)), sha256 TEXT NOT NULL,
            body BLOB NOT NULL, UNIQUE(draft,number)
        ) STRICT;
        CREATE UNIQUE INDEX planning_slot ON proposals(held) WHERE held=1;",
    )?;
    Ok(())
}

// Older draft storage has no journal until its first write upgrades it.
pub(super) fn exists(db: &Connection) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='proposals')",
        [],
        |row| row.get(0),
    )?)
}

pub(super) fn open(home: &Path) -> Result<Connection, Error> {
    Drafts::new(home.into())
        .history()?
        .ok_or_else(|| invalid("missing draft history"))
}

pub(super) fn next(db: &Connection, draft: &str) -> Result<i64, Error> {
    if !exists(db)? {
        return Ok(1);
    }

    Ok(db.query_row(
        "SELECT coalesce(max(number),0)+1 FROM proposals WHERE draft=?",
        [draft],
        |row| row.get(0),
    )?)
}

fn encode(record: &Record) -> Result<(Vec<u8>, String), Error> {
    record.verify()?;
    let bytes = serde_json::to_vec(record)?;

    if bytes.len() > LIMIT {
        return Err(damaged());
    }

    let sha256 = digest(&bytes);
    Ok((bytes, sha256))
}

fn fetch(
    db: &Connection,
    draft: Option<&str>,
    number: Option<i64>,
) -> Result<Option<(Record, String)>, Error> {
    let query = format!(
        "SELECT {COLUMNS} FROM proposals
        WHERE ((?1 IS NULL AND held=1) OR draft=?1) AND (?2 IS NULL OR number=?2)
        ORDER BY number DESC LIMIT 1"
    );
    db.query_row(&query, (draft, number), |row| Ok(decode(row)))
        .optional()?
        .transpose()
}

fn decode(row: &rusqlite::Row<'_>) -> Result<(Record, String), Error> {
    let sha256: String = row.get(4)?;
    let bytes: Vec<u8> = row.get(6)?;

    if row.get::<_, i64>(5)? > LIMIT as i64 || digest(&bytes) != sha256 {
        return Err(damaged());
    }

    let record: Record = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
    record.verify()?;

    if record.inputs.id != row.get::<_, String>(0)?
        || record.inputs.draft_id != row.get::<_, String>(1)?
        || record.inputs.number != row.get::<_, i64>(2)?
        || record.held() != row.get::<_, bool>(3)?
        || serde_json::to_vec(&record)? != bytes
    {
        return Err(damaged());
    }

    Ok((record, sha256))
}
