//! Keep the execution slot independent of the per-plan history. A missing
//! attempt must block a second call, while a missing history reference
//! must still allow a person to account for an intact attempt.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use super::{COLUMNS, Error, Record, damaged, decode, installed, planning, replace};
use crate::experiment::planning::{Hold, review::evaluator::record::unsettled};

pub(super) fn claim(tx: &Transaction<'_>, record: &Record, sha256: &str) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO preparation_hold(singleton,id,draft,sha256) VALUES(1,?,?,?)",
        (&record.inputs.id, &record.basis.source.draft, sha256),
    )?;
    Ok(())
}

// The row and its digest advance or disappear in the same transaction.
pub(super) fn advance(
    tx: &Transaction<'_>,
    record: &Record,
    previous: &str,
    sha256: &str,
) -> Result<(), Error> {
    if !guarded(tx)? {
        // A successor may still have to settle a format 7 attempt.
        return Ok(());
    }

    let id = &record.inputs.id;

    let changed = if record.held() {
        tx.execute(
            "UPDATE preparation_hold SET sha256=? WHERE id=? AND sha256=?",
            (sha256, id, previous),
        )?
    } else {
        tx.execute(
            "DELETE FROM preparation_hold WHERE id=? AND sha256=?",
            (id, previous),
        )?
    };

    if changed != 1 {
        return Err(damaged());
    }

    Ok(())
}

pub(in crate::experiment) fn held(db: &Connection) -> Result<bool, Error> {
    if super::super::qualification::storage::held(db)?
        || super::super::qualification::experiment::held(db)?
    {
        return Ok(true);
    }

    Ok(active(db)?.is_some())
}

/// Shown only when the record itself cannot be read.
pub(in crate::experiment::planning) fn held_draft(db: &Connection) -> Option<String> {
    db.query_row("SELECT draft FROM preparation_hold", [], |r| r.get(0))
        .or_else(|_| {
            db.query_row("SELECT draft FROM preparations WHERE held=1", [], |r| {
                r.get(0)
            })
        })
        .ok()
        .or_else(|| super::super::qualification::experiment::held_draft(db))
}

pub(super) fn active(db: &Connection) -> Result<Option<(Record, String)>, Error> {
    if !installed(db)? {
        return Ok(None);
    }

    let current = db
        .query_row(
            &format!("SELECT {COLUMNS} FROM preparations WHERE held=1"),
            [],
            |row| Ok(decode(row)),
        )
        .optional()?
        .transpose()?;

    verify(db, current.as_ref().map(|(r, sha)| (r, sha.as_str())))?;
    Ok(current)
}

pub(super) fn verify(db: &Connection, current: Option<(&Record, &str)>) -> Result<(), Error> {
    if !guarded(db)? {
        if current.is_none() {
            verify_legacy_heads(db)?;
        }

        return Ok(());
    }

    let saved: Option<(String, String, String)> = db
        .query_row("SELECT id,draft,sha256 FROM preparation_hold", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;

    match (saved, current) {
        (None, None) => Ok(()),
        (Some((id, draft, digest)), Some((r, sha)))
            if id == r.inputs.id && draft == r.basis.source.draft && digest == sha =>
        {
            Ok(())
        }
        _ => Err(damaged()),
    }
}

// A missing table at format 8 is damage. A reset header cannot conceal it.
fn guarded(db: &Connection) -> Result<bool, Error> {
    Ok(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 8
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='preparation_hold')",
                [],
                |r| r.get(0),
            )?,
    )
}

// Format 7 had only the history heads. Check each latest record before
// declaring the slot free or upgrading, including its projected held bit.
fn verify_legacy_heads(db: &Connection) -> Result<(), Error> {
    let mut query = db.prepare(
        "SELECT p.id,p.proposal,p.draft,p.number,p.held,p.sha256,length(p.body),substr(p.body,1,1048576)
         FROM preparation_heads h LEFT JOIN preparations p
         ON p.id=h.id AND p.proposal=h.proposal AND p.number=h.number",
    )?;
    let mut rows = query.query([])?;

    while let Some(row) = rows.next()? {
        if row.get::<_, Option<String>>(0)?.is_none() {
            return Err(damaged());
        }

        decode(row)?;
    }

    Ok(())
}

pub(in crate::experiment::planning) fn reconcile(
    db: &mut Connection,
) -> Result<Option<Hold>, Error> {
    let read = db.transaction()?;
    let Some((mut record, sha256)) = active(&read)? else {
        return Ok(None);
    };
    drop(read);
    let outcome = record.interrupted();

    if record.stop != outcome {
        record.stop = outcome;
        // SQLite never waits to turn a read into a write. Upgrading the one
        // above would fail as soon as anyone else is writing, and the owner
        // asks only once. The digest rejects a record that changed between.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        replace(&tx, &record, &sha256)?;
        tx.commit()?;
    }

    Ok(record.held().then(|| Hold::Unsettled {
        draft: record.basis.source.draft.clone(),
        proposal: record.inputs.id.clone(),
    }))
}

pub(in crate::experiment::planning) fn settle(home: &Path, id: &str) -> Result<(), Error> {
    let mut db = planning::open(home)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (mut record, sha256) = active(&tx)?
        .filter(|(r, _)| r.inputs.id == id)
        .ok_or_else(unsettled)?;
    record.account()?;
    replace(&tx, &record, &sha256)?;
    tx.commit()?;
    Ok(())
}
