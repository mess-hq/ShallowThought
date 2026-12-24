//! Preparations have their own table and share the execution slot. Each
//! step that can start, send or settle one derives the approval again in
//! the write transaction that records it. A withdrawal uses the same
//! database lock, so exactly one of the two comes first.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use super::{
    super::{Error, Review, invalid, journal as events, planning},
    Submission,
    basis::Loss,
    contract::Request,
    record::{Record, damaged, unsettled},
};
use crate::experiment::{
    planning::{Hold, digest, record::Stop},
    session::drafts,
    store::now_ms,
};

const LIMIT: usize = 1024 * 1024;
const COLUMNS: &str = "id,proposal,draft,number,held,sha256,length(body),substr(body,1,1048576)";

pub(in crate::experiment) fn migrate(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS preparations(
            id TEXT PRIMARY KEY, proposal TEXT NOT NULL, draft TEXT NOT NULL,
            number INTEGER NOT NULL, held INTEGER NOT NULL CHECK(held IN (0,1)),
            sha256 TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(proposal,number)
        ) STRICT;
        CREATE TABLE IF NOT EXISTS preparation_heads(
            proposal TEXT PRIMARY KEY, id TEXT NOT NULL, number INTEGER NOT NULL
        ) STRICT;
        CREATE UNIQUE INDEX IF NOT EXISTS preparation_slot ON preparations(held) WHERE held=1;",
    )?;
    Ok(())
}

// A header reset to an earlier format must not hide an outstanding call.
fn installed(db: &Connection) -> Result<bool, Error> {
    Ok(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 7
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema
                 WHERE name IN ('preparations','preparation_heads'))",
                [],
                |r| r.get(0),
            )?,
    )
}

pub(super) struct Journal {
    pub record: Record,
    home: PathBuf,
    sha256: String,
}

impl Journal {
    /// Save the intent and take the slot in the transaction that compares
    /// the approval on screen with the one on record.
    pub fn admit(
        home: &Path,
        job: &Submission,
        owner: &str,
        build: &str,
    ) -> Result<(Self, Request), Error> {
        let mut db = planning::open(home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        drafts::prepare(&tx)?;
        let review = events::load(&tx, &job.basis.source.proposal)?;
        let request = job.check(home, &tx, &review)?;

        let accepted_ms = now_ms()?;
        let record = Record {
            version: 1,
            basis: job.basis.clone(),
            inputs: job.inputs.clone(),
            grant: job.grant.clone(),
            owner: owner.into(),
            build: build.into(),
            accepted_ms,
            deadline_ms: accepted_ms + job.inputs.settings.seconds * 1000,
            attempt: None,
            draft: None,
            stop: None,
            retired: None,
        };
        record.belongs(&review)?;
        let (bytes, sha256) = encode(&record)?;
        tx.execute(
            "INSERT INTO preparations(id,proposal,draft,number,held,sha256,body)
             VALUES(?,?,?,?,1,?,?)",
            (
                &record.inputs.id,
                review.id(),
                review.draft(),
                record.inputs.number,
                &sha256,
                bytes,
            ),
        )?;
        tx.execute(
            "INSERT INTO preparation_heads(proposal,id,number) VALUES(?,?,?)
             ON CONFLICT(proposal) DO UPDATE SET id=excluded.id,number=excluded.number",
            (review.id(), &record.inputs.id, record.inputs.number),
        )?;
        tx.commit()?;
        let journal = Self {
            record,
            home: home.into(),
            sha256,
        };
        Ok((journal, request))
    }

    /// Change a copy under the write lock and keep it only once it is on
    /// disk. The change sees whether the approval still stands.
    pub fn update<T>(
        &mut self,
        change: impl FnOnce(&mut Record, &Connection, Option<Loss>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut db = planning::open(&self.home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let loss = loss(&tx, &self.record)?;
        let mut next = self.record.clone();
        let result = change(&mut next, &tx, loss)?;
        let sha256 = replace(&tx, &next, &self.sha256)?;
        tx.commit()?;
        self.sha256 = sha256;
        self.record = next;
        Ok(result)
    }

    /// A read between two steps. Only [`Self::update`] can act on it.
    pub fn loss(&self) -> Result<Option<Loss>, Error> {
        let mut db = planning::open(&self.home)?;
        let db = db.transaction()?;
        loss(&db, &self.record)
    }
}

// A busy database is an error to retry. Damage to the saved review is an
// answer: nothing on record still supports this work.
fn loss(db: &Connection, record: &Record) -> Result<Option<Loss>, Error> {
    match events::load(db, &record.basis.source.proposal) {
        Ok(review) => Ok(record.basis.loss(&review)),
        Err(Error::Invalid(_)) => Ok(Some(Loss::Unverified)),
        Err(error) => Err(error),
    }
}

// Compare the previous bytes, so neither a stale owner nor a late reply can
// replace a newer checkpoint.
fn replace(db: &Connection, record: &Record, previous: &str) -> Result<String, Error> {
    let (bytes, sha256) = encode(record)?;
    let changed = db.execute(
        "UPDATE preparations SET body=?, sha256=?, held=? WHERE id=? AND held=1 AND sha256=?",
        (bytes, &sha256, record.held(), &record.inputs.id, previous),
    )?;

    if changed != 1 {
        return Err(damaged());
    }

    Ok(sha256)
}

/// The number a new preparation takes. A missing one keeps its own.
pub(super) fn next(db: &Connection, proposal: &str) -> Result<i64, Error> {
    if !installed(db)? {
        return Ok(1);
    }

    let newest = db
        .query_row(
            "SELECT id,number FROM preparations WHERE proposal=? ORDER BY number DESC LIMIT 1",
            [proposal],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    latest(db, proposal, newest).map(|number| number + 1)
}

// The reference is stored apart from the records. Losing the newest one
// cannot promote an older draft or free its number for another call.
fn latest(db: &Connection, proposal: &str, newest: Option<(String, i64)>) -> Result<i64, Error> {
    let saved: Option<(String, i64)> = db
        .query_row(
            "SELECT id,number FROM preparation_heads WHERE proposal=?",
            [proposal],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    match (saved, newest) {
        (None, None) => Ok(0),
        (Some(saved), Some(newest)) if saved == newest => Ok(saved.1),
        (Some((_, number)), _) => Err(invalid(&format!(
            "evaluator preparation {number} was the latest for this plan and its record is missing or replaced. Older ones stay readable, but none is current. Preserve the private home"
        ))),
        (None, Some(_)) => Err(damaged()),
    }
}

/// The verified preparations for one plan, oldest first. A damaged one
/// hides neither the plan nor the records before it.
#[derive(Default)]
pub(in crate::experiment::planning::review) struct Preparations {
    pub(super) list: Vec<Record>,
    pub(super) problem: Option<String>,
    /// An intact record this plan cannot verify. It may still hold the slot
    /// and owe a person an account of its call.
    unverified: Option<Record>,
}

impl Preparations {
    pub fn read(db: &Connection, review: &Review) -> Self {
        let mut saved = Self::default();

        if let Err(error) = saved.fill(db, review) {
            saved.problem = Some(error.to_string());
        }

        saved
    }

    fn fill(&mut self, db: &Connection, review: &Review) -> Result<(), Error> {
        if !installed(db)? {
            return Ok(());
        }

        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM preparations WHERE proposal=? ORDER BY number"
        ))?;
        let mut rows = query.query([review.id()])?;

        while let Some(row) = rows.next()? {
            let (record, _) = decode(row)?;

            if record.inputs.number != self.list.len() as i64 + 1 {
                return Err(damaged());
            }

            if let Err(error) = record.belongs(review) {
                self.unverified = Some(record);
                return Err(error);
            }

            self.list.push(record);
        }

        let newest = self
            .list
            .last()
            .map(|r| (r.inputs.id.clone(), r.inputs.number));
        latest(db, review.id(), newest).map(|_| ())
    }

    pub fn intact(&self) -> Result<(), Error> {
        self.problem
            .as_ref()
            .map_or(Ok(()), |reason| Err(invalid(reason)))
    }

    pub fn open(&self) -> bool {
        self.pending().is_some()
    }

    fn pending(&self) -> Option<&Record> {
        self.unverified
            .as_ref()
            .or_else(|| self.list.last().filter(|_| self.problem.is_none()))
            .filter(|r| r.held())
    }

    pub fn cancellable(&self, offline: bool) -> Option<&str> {
        self.pending()
            .filter(|r| !offline && r.stop.is_none())
            .map(|r| r.inputs.id.as_str())
    }

    pub fn unsettled(&self, offline: bool) -> Option<&str> {
        self.pending()
            .filter(|r| r.outstanding() && (offline || r.stop == Some(Stop::Uncertain)))
            .map(|r| r.inputs.id.as_str())
    }
}

pub(in crate::experiment) fn held(db: &Connection) -> Result<bool, Error> {
    Ok(installed(db)?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM preparations WHERE held=1)",
            [],
            |r| r.get(0),
        )?)
}

/// Shown only when the record itself cannot be read.
pub(in crate::experiment::planning) fn held_draft(db: &Connection) -> Option<String> {
    db.query_row("SELECT draft FROM preparations WHERE held=1", [], |r| {
        r.get(0)
    })
    .ok()
}

fn active(db: &Connection) -> Result<Option<(Record, String)>, Error> {
    if !installed(db)? {
        return Ok(None);
    }

    db.query_row(
        &format!("SELECT {COLUMNS} FROM preparations WHERE held=1"),
        [],
        |row| Ok(decode(row)),
    )
    .optional()?
    .transpose()
}

pub(in crate::experiment::planning) fn reconcile(
    db: &Connection,
    home: &Path,
) -> Result<Option<Hold>, Error> {
    let Some((mut record, sha256)) = active(db)? else {
        return Ok(None);
    };
    let outcome = record.interrupted();

    if record.stop != outcome {
        record.stop = outcome;
        replace(&planning::open(home)?, &record, &sha256)?;
    }

    Ok(record.held().then(|| Hold::Unsettled {
        draft: record.basis.source.draft.clone(),
        proposal: record.inputs.id.clone(),
    }))
}

pub(in crate::experiment::planning) fn settle(home: &Path, id: &str) -> Result<(), Error> {
    let db = planning::open(home)?;
    let (mut record, sha256) = active(&db)?
        .filter(|(r, _)| r.inputs.id == id)
        .ok_or_else(unsettled)?;
    record.account()?;
    replace(&db, &record, &sha256).map(|_| ())
}

fn encode(record: &Record) -> Result<(Vec<u8>, String), Error> {
    record.check()?;
    let bytes = serde_json::to_vec(record)?;

    if bytes.len() > LIMIT {
        return Err(damaged());
    }

    let sha256 = digest(&bytes);
    Ok((bytes, sha256))
}

fn decode(row: &Row<'_>) -> Result<(Record, String), Error> {
    let sha256: String = row.get(5)?;
    let bytes: Vec<u8> = row.get(7)?;

    if row.get::<_, i64>(6)? > LIMIT as i64 || digest(&bytes) != sha256 {
        return Err(damaged());
    }

    let record: Record = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
    record.check()?;
    let source = &record.basis.source;

    if record.inputs.id != row.get::<_, String>(0)?
        || source.proposal != row.get::<_, String>(1)?
        || source.draft != row.get::<_, String>(2)?
        || record.inputs.number != row.get::<_, i64>(3)?
        || record.held() != row.get::<_, bool>(4)?
        || serde_json::to_vec(&record)? != bytes
    {
        return Err(damaged());
    }

    Ok((record, sha256))
}
