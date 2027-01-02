//! Rounds have their own table and share the execution slot. No round
//! writes a review event, so none can change a plan or its approval.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};

use super::{
    super::{Error, Review, invalid, journal as events, planning, slot_free, stale},
    Submission,
    contract::Request,
    record::{Record, damaged, unsettled},
    terms::{Terms, changed},
};
use crate::experiment::{
    definition::agents::DraftSettings,
    planning::{Hold, digest, record::Stop},
    session::drafts,
    store::now_ms,
};

const LIMIT: usize = 1024 * 1024;
const COLUMNS: &str = "id,proposal,draft,number,held,sha256,length(body),substr(body,1,1048576)";

pub(in crate::experiment) fn migrate(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS rounds(
            id TEXT PRIMARY KEY, proposal TEXT NOT NULL, draft TEXT NOT NULL,
            number INTEGER NOT NULL, held INTEGER NOT NULL CHECK(held IN (0,1)),
            sha256 TEXT NOT NULL, body BLOB NOT NULL, UNIQUE(proposal,number)
        ) STRICT;
        CREATE UNIQUE INDEX IF NOT EXISTS round_slot ON rounds(held) WHERE held=1;",
    )?;
    Ok(())
}

// A header reset to an earlier format must not hide an outstanding round.
fn installed(db: &Connection) -> Result<bool, Error> {
    Ok(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 6
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='rounds')",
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
    pub fn admit(
        home: &Path,
        job: &Submission,
        request: &Request,
        owner: &str,
        build: &str,
    ) -> Result<Self, Error> {
        let mut db = planning::open(home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        drafts::prepare(&tx)?;
        let review = events::load(&tx, &job.stamp.source.proposal)?;
        job.check(home, &tx, &review, request)?;

        let accepted_ms = now_ms()?;
        let record = Record {
            version: 1,
            stamp: job.stamp.clone(),
            inputs: job.inputs.clone(),
            grant: job.grant.clone(),
            owner: owner.into(),
            build: build.into(),
            accepted_ms,
            deadline_ms: accepted_ms + job.inputs.terms.seconds * 1000,
            attempts: Vec::new(),
            stop: None,
        };
        record.belongs(&review)?;
        let (bytes, sha256) = encode(&record)?;
        tx.execute(
            "INSERT INTO rounds(id,proposal,draft,number,held,sha256,body) VALUES(?,?,?,?,1,?,?)",
            (
                &record.inputs.id,
                review.id(),
                review.draft(),
                record.inputs.number,
                &sha256,
                bytes,
            ),
        )?;
        tx.commit()?;
        Ok(Self {
            record,
            home: home.into(),
            sha256,
        })
    }

    /// Change a copy and keep it only once it is on disk. A failed write
    /// cannot leave a sibling saving a launch that never happened.
    pub fn update<T>(
        &mut self,
        change: impl FnOnce(&mut Record) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut next = self.record.clone();
        let result = change(&mut next)?;
        self.sha256 = replace(&self.home, &next, &self.sha256)?;
        self.record = next;
        Ok(result)
    }
}

// Compare the previous bytes, so neither a stale owner nor a late reply can
// replace a newer checkpoint.
fn replace(home: &Path, record: &Record, previous: &str) -> Result<String, Error> {
    let (bytes, sha256) = encode(record)?;
    let changed = planning::open(home)?.execute(
        "UPDATE rounds SET body=?, sha256=?, held=? WHERE id=? AND held=1 AND sha256=?",
        (bytes, &sha256, record.held(), &record.inputs.id, previous),
    )?;

    if changed != 1 {
        return Err(damaged());
    }

    Ok(sha256)
}

impl Submission {
    fn check(
        &self,
        home: &Path,
        db: &Connection,
        review: &Review,
        request: &Request,
    ) -> Result<(), Error> {
        if !review.current() || self.stamp != review.stamp() {
            return Err(stale());
        }

        review.check_round()?;
        slot_free(db)?;

        if self.inputs.number != next(db, review.id())? {
            return Err(invalid("another round was saved. Reload and preview again"));
        }

        let settings = DraftSettings::research(home, db, review.draft())?;
        let terms = Terms::bind(
            &settings,
            &self.inputs.terms.names(),
            &self.launches,
            OsStr::from_bytes(&self.path),
        )?;
        let expected = super::record::Inputs::new(
            self.inputs.id.clone(),
            self.inputs.number,
            request,
            &self.inputs.question,
            terms,
        )?;

        // The grant covers every displayed term. Compare the whole digest.
        if self.grant != expected.grant(&self.stamp)?
            || self.grant != self.inputs.grant(&self.stamp)?
        {
            return Err(changed());
        }

        settings.pin(db)
    }
}

pub(super) fn next(db: &Connection, proposal: &str) -> Result<i64, Error> {
    if !installed(db)? {
        return Ok(1);
    }

    Ok(db.query_row(
        "SELECT COALESCE(MAX(number),0)+1 FROM rounds WHERE proposal=?",
        [proposal],
        |r| r.get(0),
    )?)
}

/// The verified rounds about one plan, oldest first. A damaged round hides
/// neither the plan nor the rounds before it.
#[derive(Default)]
pub(in crate::experiment::planning::review) struct Rounds {
    pub(super) list: Vec<Record>,
    pub(super) problem: Option<String>,
    /// Intact calls outside the verified prefix. Their answers cannot be used.
    pub(super) accounting_only: Vec<Record>,
}

impl Rounds {
    pub(in super::super) fn count_calls(&self, progress: &mut super::super::progress::Providers) {
        for round in &self.list {
            if round.held() {
                progress.held = Some(super::super::progress::Job::new(
                    &round.inputs.id,
                    round.deadline_ms,
                    round.inputs.terms.assignments.len(),
                    round.attempts.len(),
                    round
                        .attempts
                        .iter()
                        .filter(|a| a.completion.is_some())
                        .count(),
                ));
            }

            for attempt in &round.attempts {
                progress.total.add(attempt.completion.as_ref());
            }
        }
    }

    pub fn read(db: &Connection, review: &Review) -> Self {
        let mut rounds = Self::default();

        if let Err(error) = rounds.fill(db, review) {
            rounds.problem = Some(error.to_string());
            rounds.accounting_only =
                Self::recover(db, review.draft(), Some(review.id()), rounds.list.len())
                    .unwrap_or_default();
        }

        rounds
    }

    fn fill(&mut self, db: &Connection, review: &Review) -> Result<(), Error> {
        if !installed(db)? {
            return Ok(());
        }

        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM rounds WHERE proposal=? ORDER BY number"
        ))?;
        let mut rows = query.query([review.id()])?;

        while let Some(row) = rows.next()? {
            let (record, _) = decode(row)?;

            if record.inputs.number != self.list.len() as i64 + 1 {
                return Err(damaged());
            }

            record.belongs(review)?;
            self.list.push(record);
        }

        Ok(())
    }

    // The owner can settle a valid round even if an earlier one disappeared.
    // Its own digest and grant still establish who was asked, before and after
    // accounting. Never restore the broken prefix or display answers from here.
    pub(super) fn recover(
        db: &Connection,
        draft: &str,
        proposal: Option<&str>,
        after: usize,
    ) -> Result<Vec<Record>, Error> {
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM rounds
             WHERE draft=?1 AND (?2 IS NULL OR proposal=?2) AND number>?3
             ORDER BY proposal,number"
        ))?;
        let mut rows = query.query((draft, proposal, after as i64))?;
        let mut calls = Vec::new();

        while let Some(row) = rows.next()? {
            if let Ok((record, _)) = decode(row)
                && (record.held() || record.stop == Some(Stop::Accounted))
            {
                calls.push(record);
            }
        }

        Ok(calls)
    }

    pub fn intact(&self) -> Result<(), Error> {
        self.problem
            .as_ref()
            .map_or(Ok(()), |reason| Err(invalid(reason)))
    }

    pub fn open(&self) -> bool {
        self.pending().is_some()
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
            "SELECT EXISTS(SELECT 1 FROM rounds WHERE held=1)",
            [],
            |r| r.get(0),
        )?)
}

/// Shown only when the round itself cannot be read.
pub(in crate::experiment::planning) fn held_draft(db: &Connection) -> Option<String> {
    db.query_row("SELECT draft FROM rounds WHERE held=1", [], |r| r.get(0))
        .ok()
}

fn active(db: &Connection) -> Result<Option<(Record, String)>, Error> {
    if !installed(db)? {
        return Ok(None);
    }

    db.query_row(
        &format!("SELECT {COLUMNS} FROM rounds WHERE held=1"),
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
        replace(home, &record, &sha256)?;
    }

    Ok(record.held().then(|| Hold::Unsettled {
        draft: record.stamp.source.draft.clone(),
        proposal: record.inputs.id.clone(),
    }))
}

pub(in crate::experiment::planning) fn settle(home: &Path, id: &str) -> Result<(), Error> {
    let (mut record, sha256) = active(&planning::open(home)?)?
        .filter(|(r, _)| r.inputs.id == id)
        .ok_or_else(unsettled)?;
    record.account()?;
    replace(home, &record, &sha256).map(|_| ())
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
    let source = &record.stamp.source;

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
