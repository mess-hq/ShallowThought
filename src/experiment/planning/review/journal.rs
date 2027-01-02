//! Append-only review events. The head guards against a missing final
//! withdrawal or revision. Hashes detect damage, not a forged database.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

use super::{
    Decision, Error, Intent, Permit, Review, Stamp,
    continuation::Reason,
    damaged, invalid, planning, position, stale,
    turns::{Completion, Mark},
};
use crate::experiment::{bundle::digest, planning::Hold, session::drafts, store::now_ms};

const MAX_EVENT: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    pub number: i64,
    pub sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    version: u32,
    stamp: Stamp,
    entry: Entry,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Entry {
    Intent(Box<Intent>),
    Completion(Box<Completion>),
    Mark { id: String, kind: Mark, at_ms: u64 },
    Decision(Decision),
    Skipped(Reason),
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

pub(in crate::experiment::planning) struct Held {
    pub draft: String,
    pub proposal: String,
    pub id: String,
}

pub(in crate::experiment) fn migrate(db: &Connection) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_events(
            proposal TEXT NOT NULL, number INTEGER NOT NULL, sha256 TEXT NOT NULL,
            body BLOB NOT NULL, active TEXT, PRIMARY KEY(proposal, number)
        ) STRICT;
        CREATE TABLE IF NOT EXISTS review_heads(
            proposal TEXT PRIMARY KEY, draft TEXT NOT NULL, number INTEGER NOT NULL,
            sha256 TEXT NOT NULL, active TEXT
        ) STRICT;
        CREATE UNIQUE INDEX IF NOT EXISTS review_slot ON review_heads((1)) WHERE active IS NOT NULL;",
    )?;
    Ok(())
}

fn installed(db: &Connection) -> Result<bool, Error> {
    // Never ignore a withdrawal or outstanding turn just because the
    // database header was reset to an earlier draft format.
    Ok(db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 3
        || db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name IN ('review_events','review_heads'))",
            [],
            |r| r.get(0),
        )?)
}

pub(in crate::experiment::planning) fn has_history(
    db: &Connection,
    draft: &str,
) -> Result<bool, Error> {
    Ok(installed(db)?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM review_heads WHERE draft=?1) OR
                    EXISTS(SELECT 1 FROM review_events r JOIN proposals p ON r.proposal=p.id
                           WHERE p.draft=?1)",
            [draft],
            |r| r.get(0),
        )?)
}

/// A review whose request is gone proves that a request was lost.
pub(in crate::experiment::planning) fn orphaned(
    db: &Connection,
    draft: &str,
) -> Result<bool, Error> {
    Ok(installed(db)?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM review_heads h WHERE h.draft=?
                 AND NOT EXISTS(SELECT 1 FROM proposals p WHERE p.id=h.proposal))",
            [draft],
            |r| r.get(0),
        )?)
}

pub(in crate::experiment::planning) fn active(db: &Connection) -> Result<Option<Held>, Error> {
    if !installed(db)? {
        return Ok(None);
    }

    // A missing or cleared head must not make a lost call disappear.
    // Check its projection against the immutable event at the tip without
    // deserializing every historical reply on each admission.
    let inconsistent: bool = db.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM review_events e LEFT JOIN review_heads h ON h.proposal=e.proposal
             WHERE e.active IS NOT NULL AND (h.number IS NULL OR e.number>h.number)
         ) OR EXISTS(
             SELECT 1 FROM review_heads h LEFT JOIN review_events e
             ON e.proposal=h.proposal AND e.number=h.number
             WHERE e.number IS NULL OR h.active IS NOT e.active OR
                   (h.active IS NOT NULL AND h.sha256 IS NOT e.sha256)
         )",
        [],
        |r| r.get(0),
    )?;

    if inconsistent {
        return Err(damaged());
    }

    Ok(db
        .query_row(
            "SELECT draft,proposal,active FROM review_heads WHERE active IS NOT NULL",
            [],
            |r| {
                Ok(Held {
                    draft: r.get(0)?,
                    proposal: r.get(1)?,
                    id: r.get(2)?,
                })
            },
        )
        .optional()?)
}

pub(in crate::experiment::planning) fn reconcile(
    db: &mut Connection,
    home: &Path,
) -> Result<Option<Hold>, Error> {
    // A person can withdraw an approval while a question is open. Without
    // one snapshot, that commit between the events and their head reads as
    // damage, and the owner asks only once.
    let read = db.transaction()?;
    let Some(held) = active(&read)? else {
        return Ok(None);
    };
    let review = load(&read, &held.proposal)?;
    // The mark commits on its own connection, which waits for this snapshot.
    drop(read);
    let pending = review
        .pending()
        .filter(|t| t.id() == held.id)
        .ok_or_else(damaged)?;

    if pending.mark != Some(Mark::Lost) {
        mark(home, &held.proposal, &held.id, Mark::Lost)?;
    }

    Ok(Some(Hold::Unsettled {
        draft: held.draft,
        proposal: held.id,
    }))
}

pub(in crate::experiment::planning) fn settle(home: &Path, id: &str) -> Result<(), Error> {
    let held = active(&planning::open(home)?)?
        .filter(|h| h.id == id)
        .ok_or_else(|| invalid("no such unsettled review call"))?;
    mark(home, &held.proposal, id, Mark::Account)
}

// Only the owner's recovery writes these. A person's cancellation is
// checked against the saved review first.
fn mark(home: &Path, proposal: &str, id: &str, kind: Mark) -> Result<(), Error> {
    append(home, proposal, |_, _| {
        Ok((
            Entry::Mark {
                id: id.into(),
                kind,
                at_ms: now_ms()?,
            },
            (),
        ))
    })
}

pub(super) fn load(db: &Connection, id: &str) -> Result<Review, Error> {
    let (record, sha256) = planning::find(db, id)?;
    let position = position(db, &record)?;
    let review = Review::read(db, &record, &sha256, position)?.ok_or_else(stale)?;
    review.intact()?;
    Ok(review)
}

/// Re-read the exact chain in the write transaction. No provider work or
/// user interaction happens while the database is locked.
pub(super) fn append<T>(
    home: &Path,
    proposal: &str,
    prepare: impl FnOnce(&Review, &Connection) -> Result<(Entry, T), Error>,
) -> Result<T, Error> {
    let mut db = planning::open(home)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut review = load(&tx, proposal)?;
    let (entry, result) = prepare(&review, &tx)?;
    drafts::prepare(&tx)?;
    let format = tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?;

    // A busy older writer must be able to read its own settlement. No
    // new grant or decision can be written under the old rules.
    let version = match format {
        5..=drafts::FORMAT => 2,
        3 | 4 if matches!(entry, Entry::Mark { .. } | Entry::Completion(_)) => 1,
        _ => {
            return Err(invalid(&format!(
                "a format {format} request still holds the slot. Wait for settlement or account for the call before saving a review"
            )));
        }
    };

    let event = Event {
        version,
        stamp: review.stamp(),
        entry,
    };
    let bytes = serde_json::to_vec(&event)?;

    if bytes.len() > MAX_EVENT {
        return Err(invalid("review event too large to retain"));
    }

    let link = Link {
        number: next(&review),
        sha256: digest(&bytes),
    };
    apply(&mut review, event, &link)?;

    let active = review.pending().map(super::Turn::id);
    tx.execute(
        "INSERT INTO review_events(proposal,number,sha256,body,active) VALUES(?,?,?,?,?)",
        (proposal, link.number, &link.sha256, bytes, active),
    )?;
    tx.execute(
        "INSERT INTO review_heads(proposal,draft,number,sha256,active) VALUES(?,?,?,?,?)
         ON CONFLICT(proposal) DO UPDATE SET number=excluded.number,sha256=excluded.sha256,
             active=excluded.active",
        (proposal, review.draft(), link.number, &link.sha256, active),
    )?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn replay(db: &Connection, review: &mut Review) -> Result<(), Error> {
    if !installed(db)? {
        return Ok(());
    }

    let mut query = db.prepare(
        "SELECT number,sha256,length(body),substr(body,1,?),active FROM review_events
         WHERE proposal=? ORDER BY number",
    )?;
    let mut rows = query.query((MAX_EVENT as i64, review.id()))?;

    while let Some(row) = rows.next()? {
        let link = Link {
            number: row.get(0)?,
            sha256: row.get(1)?,
        };
        let bytes: Vec<u8> = row.get(3)?;

        if link.number != next(review)
            || row.get::<_, i64>(2)? > MAX_EVENT as i64
            || digest(&bytes) != link.sha256
        {
            return Err(damaged());
        }

        let event = decode(&bytes)?;
        apply(review, event, &link)?;

        if row.get::<_, Option<String>>(4)?.as_deref() != review.pending().map(super::Turn::id) {
            return Err(damaged());
        }
    }

    let head = db
        .query_row(
            "SELECT number,sha256,active,draft FROM review_heads WHERE proposal=?",
            [review.id()],
            |r| {
                Ok((
                    Link {
                        number: r.get(0)?,
                        sha256: r.get(1)?,
                    },
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;

    match (head, &review.tip) {
        (None, None) => Ok(()),
        (Some((link, active, draft)), Some(tip))
            if &link == tip
                && draft == review.draft()
                && active.as_deref() == review.pending().map(super::Turn::id) =>
        {
            Ok(())
        }
        _ => Err(damaged()),
    }
}

fn next(review: &Review) -> i64 {
    review.tip.as_ref().map_or(1, |link| link.number + 1)
}

fn decode(bytes: &[u8]) -> Result<Event, Error> {
    let header: Version = serde_json::from_slice(bytes).map_err(|_| damaged())?;

    if !matches!(header.version, 1 | 2) {
        return Err(invalid(
            "unsupported review history version. Use the tho build that wrote it",
        ));
    }

    let event = serde_json::from_slice(bytes).map_err(|_| damaged())?;

    if serde_json::to_vec(&event)? != bytes {
        return Err(damaged());
    }

    Ok(event)
}

fn apply(review: &mut Review, event: Event, link: &Link) -> Result<(), Error> {
    let legacy = event.version == 1;

    // Only an idle journal can cross the version boundary. A v1 intent
    // must settle under its own grant, even during owner recovery.
    if event.stamp != review.stamp()
        || (legacy && review.requires_v2)
        || (!legacy && !review.requires_v2 && review.pending().is_some())
    {
        return Err(damaged());
    }

    let mut next = None;

    match event.entry {
        Entry::Intent(intent) => review.begin(*intent, legacy)?,
        Entry::Completion(done) if legacy && done.operation_expired => return Err(damaged()),
        Entry::Completion(done) => {
            review.complete(*done)?;

            if !legacy {
                next = review.turns.last().and_then(Permit::correction);
            }
        }
        Entry::Mark { id, kind, .. } => review.mark(&id, kind)?,
        Entry::Decision(decision) => review.record(decision, link, legacy)?,
        Entry::Skipped(reason) if !legacy && review.permit.is_some() => {
            // Only the first event can consume the proposal's permit.
            // A later, separately funded review resets the current skip.
            if review.tip.is_none() {
                review.initial_review_expired = matches!(reason, Reason::Deadline);
            }

            review.skipped = Some(reason);
        }
        Entry::Skipped(_) => return Err(damaged()),
    }

    review.permit = next;
    review.requires_v2 = !legacy;
    review.tip = Some(link.clone());
    Ok(())
}
