//! Which admitted request is a draft's latest. The reference is stored apart
//! from the requests, so losing the newest row cannot promote the one before.

use rusqlite::{Connection, OptionalExtension};

use super::{Error, invalid, journal, record::Record, review};
use crate::experiment::session::drafts;

/// Names a request and never repeats its plan or approval.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Head {
    pub proposal: String,
    pub number: i64,
}

impl Head {
    /// The only rule for the latest request. The stored reference has to
    /// match the newest saved request. A disagreement is never settled by
    /// falling back to the largest number that remains.
    pub fn read(db: &Connection, draft: &str) -> Result<Option<Self>, Error> {
        if !journal::exists(db)? {
            return Ok(None);
        }

        let newest = find(
            db,
            "SELECT id,number FROM proposals WHERE draft=? ORDER BY number DESC LIMIT 1",
            draft,
        )?;
        let tracked = tracked(db)?;

        let saved = if tracked {
            find(
                db,
                "SELECT proposal,number FROM proposal_heads WHERE draft=?",
                draft,
            )?
        } else {
            None
        };

        match (saved, newest) {
            (Some(saved), Some(newest)) if saved == newest => Ok(Some(saved)),
            (Some(saved), _) => Err(unknown(&format!(
                "request {} was the latest for this draft and its record is missing or replaced",
                saved.number
            ))),
            // Older storage has no reference. A draft without requests needs none.
            (None, newest) if (newest.is_none() || !tracked) && !review::orphaned(db, draft)? => {
                Ok(newest)
            }
            (None, _) => Err(unknown(
                "nothing on record confirms the latest request for this draft",
            )),
        }
    }

    /// Belongs in the transaction that stores the request itself.
    pub fn advance(db: &Connection, draft: &str, proposal: &str, number: i64) -> Result<(), Error> {
        db.execute(
            "INSERT INTO proposal_heads(draft,proposal,number) VALUES(?,?,?)
             ON CONFLICT(draft) DO UPDATE SET proposal=excluded.proposal,number=excluded.number",
            (draft, proposal, number),
        )?;
        Ok(())
    }
}

/// Where a saved request stands today. Only a current one can be reviewed,
/// approved or handed off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Position {
    Current,
    Historical,
    /// The saved reference and the requests disagree, for this reason.
    Unknown(String),
}

/// The number a new request takes. A missing request keeps its own.
pub(super) fn next(db: &Connection, draft: &str) -> Result<i64, Error> {
    Ok(Head::read(db, draft)?.map_or(1, |head| head.number + 1))
}

/// Only the first request can compete with a standalone desktop offer.
/// Verify the journal entry itself before attributing it to either client.
pub(in crate::experiment) fn first(db: &Connection, draft: &str) -> Result<Option<String>, Error> {
    if Head::read(db, draft)?.is_none() {
        return Ok(None);
    }

    let (record, _) = journal::fetch(db, Some(draft), Some(1))?
        .ok_or_else(|| unknown("the first planning record is missing"))?;
    Ok(Some(record.inputs.id))
}

pub(super) fn position(db: &Connection, record: &Record) -> Result<Position, Error> {
    let i = &record.inputs;

    let head = match Head::read(db, &i.draft_id) {
        Ok(head) => head,
        // Keep the request readable, whatever stopped this check.
        Err(reason) => return Ok(Position::Unknown(reason.to_string())),
    };

    let latest = head.is_some_and(|h| h.proposal == i.id);
    let unchanged = drafts::read(db, &i.draft_id)?.is_some_and(|d| i.matches(&d));

    Ok(if latest && unchanged {
        Position::Current
    } else {
        Position::Historical
    })
}

/// Start tracking under the draft upgrade's transaction. A draft whose latest
/// request is already in doubt gets no reference and stays in doubt.
pub(in crate::experiment) fn track(db: &Connection) -> Result<(), Error> {
    if tracked(db)? {
        return Ok(());
    }

    let drafts = db
        .prepare("SELECT DISTINCT draft FROM proposals")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    let mut heads = Vec::new();

    for draft in drafts {
        match Head::read(db, &draft) {
            Ok(head) => heads.extend(head.map(|h| (draft, h))),
            Err(Error::Invalid(_)) => {}
            Err(error) => return Err(error),
        }
    }

    db.execute_batch(
        "CREATE TABLE proposal_heads(
            draft TEXT PRIMARY KEY, proposal TEXT NOT NULL, number INTEGER NOT NULL
        ) STRICT;",
    )?;

    for (draft, head) in heads {
        Head::advance(db, &draft, &head.proposal, head.number)?;
    }

    Ok(())
}

// Never fall back to counting rows just because the database header was
// reset to an earlier draft format or the table was dropped.
fn tracked(db: &Connection) -> Result<bool, Error> {
    Ok(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 4
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='proposal_heads')",
                [],
                |r| r.get(0),
            )?,
    )
}

fn find(db: &Connection, query: &str, draft: &str) -> Result<Option<Head>, Error> {
    Ok(db
        .query_row(query, [draft], |row| {
            Ok(Head {
                proposal: row.get(0)?,
                number: row.get(1)?,
            })
        })
        .optional()?)
}

fn unknown(reason: &str) -> Error {
    invalid(&format!(
        "{reason}. Saved requests stay readable, but none is current. Preserve the private home and continue in a new draft"
    ))
}
