//! A short transaction on the draft database linearizes admission with
//! edits. No SQLite transaction spans provider execution or user input.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{
    Drafts, Error, Submission, digest,
    head::{self, Head},
    invalid,
    record::{Record, Stop, damaged, unsettled, unsupported},
    review,
};
use crate::experiment::{service::HomeLock, session::drafts, store::now_ms};

const LIMIT: usize = 1024 * 1024;
const COLUMNS: &str = "id, draft, number, held, sha256, length(body), substr(body,1,1048576)";

// Another version has its own fields and rules. Read this one field
// first, so that such a record is unsupported here rather than damaged.
#[derive(serde::Deserialize)]
struct Versioned {
    version: u32,
}

pub(super) struct Journal {
    pub record: Record,
    home: PathBuf,
    sha256: String,
}

impl Journal {
    pub fn continuation(&self) -> Option<review::Continuation> {
        review::Continuation::proposal(&self.home, &self.record, &self.sha256)
    }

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

        if inputs.number != head::next(&tx, &inputs.draft_id)? {
            return Err(invalid(
                "another request was saved. Inspect it before planning again",
            ));
        }

        submission.standing.check(&tx, &inputs.draft_id)?;
        submission.check(home, &tx)?;
        drafts::prepare(&tx)?;

        if review::active(&tx)?.is_some() {
            return Err(invalid("a review call holds the execution slot"));
        }

        if let Some((held, _)) = fetch(&tx, None, None)? {
            return Err(invalid(&format!(
                "a planning attempt for {} is unaccounted for. Do not retry",
                held.inputs.draft_id
            )));
        }

        let record = Record::new(submission, owner, build, now_ms()?);
        let (bytes, sha256) = encode(&record)?;
        tx.execute(
            "INSERT INTO proposals(id,draft,number,held,sha256,body) VALUES(?,?,?,1,?,?)",
            (&inputs.id, &inputs.draft_id, inputs.number, &sha256, bytes),
        )?;
        // From this commit on, the request before it is history for good.
        Head::advance(&tx, &inputs.draft_id, &inputs.id, inputs.number)?;

        #[cfg(test)]
        {
            tx.cache_flush()?;
            crate::experiment::tests::checkpoint("planning-admission");
        }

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

/// Why the owner cannot hand out the execution slot. A person resolves it
/// from the named draft, so every refusal says which one.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Hold {
    Unsettled {
        draft: String,
        proposal: String,
    },
    Unreadable {
        draft: Option<String>,
        reason: String,
    },
}

impl std::fmt::Display for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsettled { draft, proposal } => {
                let kind = if proposal.starts_with("review-") {
                    "review"
                } else {
                    "planning"
                };

                write!(
                    f,
                    "an unsettled {kind} call for {draft} holds the execution slot. Reopen that draft to inspect it and record the accounting"
                )
            }
            Self::Unreadable { draft, reason } => {
                let subject = draft
                    .as_ref()
                    .map_or(String::new(), |d| format!(" for {d}"));
                write!(
                    f,
                    "cannot check planning history{subject} ({reason}). The execution slot stays blocked"
                )
            }
        }
    }
}

/// Only the owner can call this, between planning threads. If a held row
/// cannot be checked, the slot cannot safely go to another process.
pub(in crate::experiment) fn reconcile(owner: &HomeLock) -> Option<Hold> {
    let home = owner.dir();
    interrupted(home).unwrap_or_else(|e| {
        Some(Hold::Unreadable {
            draft: held_draft(home),
            reason: e.to_string(),
        })
    })
}

/// Record a person's accounting for the one unsettled call. Compare the
/// previous bytes, so neither a late writer nor a repeat changes the record.
pub(in crate::experiment) fn settle(owner: &HomeLock, id: &str) -> Result<(), Error> {
    if id.starts_with("review-") {
        return review::settle(owner.dir(), id);
    }

    let mut db = open(owner.dir())?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if !exists(&tx)? {
        return Err(unsettled());
    }

    let Some((mut record, previous)) = fetch(&tx, None, None)? else {
        return Err(unsettled());
    };

    if record.inputs.id != id {
        return Err(unsettled());
    }

    record.account()?;
    let (bytes, sha256) = encode(&record)?;
    let changed = tx.execute(
        "UPDATE proposals SET body=?, sha256=?, held=0 WHERE id=? AND held=1 AND sha256=?",
        (bytes, &sha256, id, &previous),
    )?;

    if changed != 1 {
        return Err(damaged());
    }

    tx.commit()?;
    Ok(())
}

// Losing an intent is different from stopping between two settled calls.
fn interrupted(home: &Path) -> Result<Option<Hold>, Error> {
    let Some(db) = Drafts::new(home.into()).history()? else {
        return Ok(None);
    };

    if !exists(&db)? {
        return review::reconcile(&db, home);
    }

    let Some((record, sha256)) = fetch(&db, None, None)? else {
        return review::reconcile(&db, home);
    };

    let mut journal = Journal {
        record,
        home: home.into(),
        sha256,
    };

    if journal.record.stop != Some(Stop::Uncertain) {
        let outcome = journal.record.interrupted();
        journal.record.stop = Some(outcome);
        journal.save()?;
    }

    let inputs = &journal.record.inputs;
    Ok(
        (journal.record.stop == Some(Stop::Uncertain)).then(|| Hold::Unsettled {
            draft: inputs.draft_id.clone(),
            proposal: inputs.id.clone(),
        }),
    )
}

// The row's own column still names the draft when its body cannot be read.
// Show it only if it has the shape of an ID this program generates.
fn held_draft(home: &Path) -> Option<String> {
    let db = Drafts::new(home.into()).history().ok()??;
    let draft: String = db
        .query_row("SELECT draft FROM proposals WHERE held=1", [], |row| {
            row.get(0)
        })
        .ok()
        .or_else(|| {
            db.query_row(
                "SELECT draft FROM review_heads WHERE active IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .ok()
        })?;
    drafts::draft_id(&draft).is_some().then_some(draft)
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

pub(in crate::experiment) fn held(db: &Connection) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM proposals WHERE held=1)",
        [],
        |row| row.get(0),
    )?)
}

/// Neither kind of call holds the slot. A slot that cannot be checked counts
/// as busy, because its owner may still have a reply to save.
pub(in crate::experiment) fn idle(db: &Connection) -> Result<bool, Error> {
    Ok(!held(db)? && matches!(review::active(db), Ok(None)))
}

pub(super) fn open(home: &Path) -> Result<Connection, Error> {
    Drafts::new(home.into())
        .history()?
        .ok_or_else(|| invalid("missing draft history"))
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

pub(super) fn find(db: &Connection, id: &str) -> Result<(Record, String), Error> {
    let missing = || invalid("no such proposal in this private home");

    if !exists(db)? {
        return Err(missing());
    }

    db.query_row(
        &format!("SELECT {COLUMNS} FROM proposals WHERE id=?"),
        [id],
        |row| Ok(decode(row)),
    )
    .optional()?
    .ok_or_else(missing)?
}

pub(super) fn fetch(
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

    let seen: Versioned = serde_json::from_slice(&bytes).map_err(|_| damaged())?;

    if !matches!(seen.version, 1 | 2) {
        return Err(unsupported());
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
