//! Preparations have their own table and share the execution slot. Each
//! step that can start, send or settle one derives the approval again in
//! the write transaction that records it. A withdrawal uses the same
//! database lock, so exactly one of the two comes first.

mod outcome;
mod slot;

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior};

use super::{
    super::{Error, Review, invalid, journal as events, planning},
    Submission,
    basis::Loss,
    contract::Request,
    record::{Record, damaged},
};
use crate::experiment::{
    planning::{digest, record::Stop},
    session::drafts,
    store::now_ms,
};

pub(in crate::experiment) use slot::held;
pub(in crate::experiment::planning) use slot::{held_draft, reconcile, settle};

pub(super) const LIMIT: usize = 1024 * 1024;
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
        CREATE TABLE IF NOT EXISTS preparation_hold(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            id TEXT NOT NULL, draft TEXT NOT NULL, sha256 TEXT NOT NULL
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
                 WHERE name IN ('preparations','preparation_heads','preparation_hold'))",
                [],
                |r| r.get(0),
            )?,
    )
}

pub(super) struct Journal {
    pub record: Record,
    home: PathBuf,
    sha256: String,
    observed_loss: Option<Loss>,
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

        if let Some(authority) = job
            .inputs
            .generated
            .as_ref()
            .and_then(|terms| terms.validation.as_ref())
            && !authority.current(accepted_ms)
        {
            return Err(invalid("the review confirmation expired. Preview again"));
        }

        let record = Record {
            version: request.version,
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
            products: job.inputs.generated.as_ref().map(|_| Default::default()),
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
        slot::claim(&tx, &record, &sha256)?;
        tx.commit()?;
        let journal = Self {
            record,
            home: home.into(),
            sha256,
            observed_loss: None,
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

        if slot::active(&tx)?.is_none_or(|(_, sha)| sha != self.sha256) {
            return Err(damaged());
        }

        let loss = loss(&tx, &self.record)?.or(self.observed_loss);
        let mut next = self.record.clone();
        let result = change(&mut next, &tx, loss)?;
        let sha256 = replace(&tx, &next, &self.sha256)?;
        tx.commit()?;
        self.sha256 = sha256;
        self.record = next;
        Ok(result)
    }

    /// Once the owner sees grounds to stop, a failed retirement write or
    /// a restored reference must never make a racing reply count again.
    pub fn observe_loss(&mut self) -> Result<Option<Loss>, Error> {
        let mut db = planning::open(&self.home)?;
        let db = db.transaction()?;
        self.observed_loss = loss(&db, &self.record)?.or(self.observed_loss);
        Ok(self.observed_loss)
    }
}

// A busy database is an error to retry. Damage to the saved review is an
// answer: nothing on record still supports this work.
fn loss(db: &Connection, record: &Record) -> Result<Option<Loss>, Error> {
    match events::load(db, &record.basis.source.proposal) {
        Ok(review) => Ok(record.basis.loss(&review).or_else(|| {
            let current = review.preparations.pending();
            let verified = review.preparations.problem.is_none()
                && record
                    .inputs
                    .generated
                    .as_ref()
                    .is_none_or(|terms| review.tip.as_ref() == Some(&terms.review_head))
                && current.is_some_and(|r| r.inputs.id == record.inputs.id);
            (!verified).then_some(Loss::Preparation)
        })),
        Err(Error::Invalid(_)) => Ok(Some(Loss::Unverified)),
        Err(error) => Err(error),
    }
}

// Compare the previous bytes, so neither a stale owner nor a late reply can
// replace a newer checkpoint.
fn replace(db: &Transaction<'_>, record: &Record, previous: &str) -> Result<String, Error> {
    let (bytes, sha256) = encode(record)?;
    let changed = db.execute(
        "UPDATE preparations SET body=?, sha256=?, held=? WHERE id=? AND held=1 AND sha256=?",
        (bytes, &sha256, record.held(), &record.inputs.id, previous),
    )?;

    if changed != 1 {
        return Err(damaged());
    }

    slot::advance(db, record, previous, &sha256)?;
    outcome::save(db, record, &sha256)?;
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
    pub(super) qualifications: std::collections::BTreeMap<i64, Vec<String>>,
    pub(super) active_qualification: Option<String>,
    pub(super) active_experiment: Option<String>,
    pub(super) experiments: std::collections::BTreeMap<i64, String>,
    pub(in crate::experiment::planning::review) experiment_summary: Option<String>,
    pub(super) assignments: super::assignment::Assignments,
    pub(super) problem: Option<String>,
    /// Only the slot and independently checked receipts survive a replay gap.
    accounting_only: Vec<Record>,
}

impl Preparations {
    pub(in super::super) fn count_calls(&self, progress: &mut super::super::progress::Providers) {
        for record in &self.list {
            progress.preparation_id = Some(record.inputs.id.clone());
            let attempts = record.attempt.iter().chain(record.second());

            if record.held() {
                let both = record.inputs.stage() == Some(super::generated::Stage::Both);
                progress.held = Some(super::super::progress::Job::new(
                    &record.inputs.id,
                    record.deadline_ms,
                    1 + usize::from(both),
                    attempts.clone().count(),
                    attempts.clone().filter(|a| a.completion.is_some()).count(),
                ));
            }

            for attempt in attempts {
                progress.total.add(attempt.completion.as_ref());
            }
        }
    }

    pub fn read(db: &Connection, review: &Review) -> Self {
        let mut saved = Self::default();

        if let Err(error) = saved.fill(db, review) {
            saved.problem = Some(error.to_string());
            saved.accounting_only =
                Self::recover(db, review.draft(), Some(review.id()), saved.list.len())
                    .unwrap_or_default();
        }

        saved.assignments = super::assignment::Assignments::read(db, review, &saved.list);
        saved
    }

    // Settlement releases the slot. A lost receipt must still be checkable
    // without treating the preparation or its products as verified history.
    pub(super) fn recover(
        db: &Connection,
        draft: &str,
        proposal: Option<&str>,
        after: usize,
    ) -> Result<Vec<Record>, Error> {
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM preparations
             WHERE draft=?1 AND (?2 IS NULL OR proposal=?2) AND number>?3 AND held=0
             ORDER BY proposal,number"
        ))?;
        let mut rows = query.query((draft, proposal, after as i64))?;
        let mut calls = Vec::new();

        while let Some(row) = rows.next()? {
            if let Ok((record, sha)) = decode(row)
                && record.stop == Some(Stop::Accounted)
                && (record.version < 3 || outcome::verify(db, &record, &sha).is_ok())
            {
                calls.push(record);
            }
        }

        // The slot may belong to another draft. Its verification gates
        // only the active call, independently of the settled receipts.
        if let Ok(Some((record, _))) = slot::active(db)
            && record.basis.source.draft == draft
            && proposal.is_none_or(|id| record.basis.source.proposal == id)
        {
            calls.push(record);
        }

        Ok(calls)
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
            let (record, sha) = decode(row)?;

            if record.inputs.number != self.list.len() as i64 + 1 {
                return Err(damaged());
            }

            if record.held() {
                slot::verify(db, Some((&record, &sha)))?;
            } else if record.version >= 3 {
                outcome::verify(db, &record, &sha)?;
            }

            if let Some(terms) = &record.inputs.generated {
                terms.verify_head(db, review, &record.basis)?;
            }

            record.verify_history(review, &self.list)?;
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
            || self.active_qualification.is_some()
            || self.active_experiment.is_some()
    }

    pub fn blocks(&self, offline: bool) -> bool {
        self.pending().is_some_and(|r| r.blocks(offline))
    }

    // A missing head alone already leaves the active call in the list.
    pub(super) fn unlisted(&self) -> impl Iterator<Item = &Record> {
        self.accounting_only.iter().filter(|r| {
            self.list
                .last()
                .is_none_or(|last| last.inputs.id != r.inputs.id)
        })
    }

    pub(in super::super) fn pending_owner(&self) -> Option<&str> {
        self.pending().map(|record| record.owner.as_str())
    }

    fn pending(&self) -> Option<&Record> {
        if self.problem.is_some() {
            return self.accounting_only.iter().find(|r| r.held());
        }

        self.list.last().filter(|r| r.held())
    }

    pub fn cancellable(&self, offline: bool) -> Option<&str> {
        if offline {
            return None;
        }

        self.pending()
            .filter(|r| r.stop.is_none())
            .map(|r| r.inputs.id.as_str())
            .or(self.active_qualification.as_deref())
            .or(self.active_experiment.as_deref())
    }

    pub fn unsettled(&self, offline: bool) -> Option<&str> {
        self.pending()
            .filter(|r| r.outstanding() && (offline || r.stop == Some(Stop::Uncertain)))
            .map(|r| r.inputs.id.as_str())
    }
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
