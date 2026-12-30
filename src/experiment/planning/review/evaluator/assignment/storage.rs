//! Append only on explicit assignment. Like preparation outcomes this is
//! additive to format 8. Neither old readers nor slot owners need these
//! tables. An independent receipt distinguishes loss from never assigned.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, types::ValueRef};

use super::super::journal;
use super::{Decision, Error, POLICY_V1, Record, Review, Snapshot, Target, Verified, invalid};
use crate::experiment::reviewed_controls::catalog::LIMIT;

#[derive(Default)]
pub(in super::super) struct Assignments {
    verified: BTreeMap<i64, Verified>,
    pub damaged: bool,
}

impl Assignments {
    pub fn read(db: &Connection, review: &Review, records: &[Record]) -> Self {
        let mut saved = Self::default();
        saved.damaged = saved.load(db, review, records).is_err();
        saved
    }

    pub fn get(&self, number: i64) -> Option<&Verified> {
        self.verified.get(&number)
    }

    /// A broken link stops current use. Still allow numbered inspection
    /// of the verified prefix, without affecting author call accounting.
    fn load(&mut self, db: &Connection, review: &Review, records: &[Record]) -> Result<(), Error> {
        if !installed(db)? {
            return Ok(());
        }

        // Reject a damaged large BLOB before SQLite materializes it.
        // Preserve the link so a missing body still blocks current use.
        let mut query = db.prepare(
            "SELECT l.number,l.id,a.preparation,
                    CASE WHEN length(a.body)<=? THEN a.body END
             FROM assignment_links l LEFT JOIN evaluator_assignments a
             ON a.proposal=l.proposal AND a.number=l.number AND a.id=l.id
             WHERE l.proposal=? ORDER BY l.number",
        )?;
        let mut rows = query.query((journal::LIMIT as i64, review.id()))?;
        let mut catalogs = BTreeMap::new();

        while let Some(row) = rows.next()? {
            let number: i64 = row.get(0)?;
            let index = usize::try_from(number)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .ok_or_else(damaged)?;
            let record = records.get(index).ok_or_else(damaged)?;
            let target = Target::recorded(review, record).map_err(|_| damaged())?;
            let version = target.interface.catalog_version();

            if let std::collections::btree_map::Entry::Vacant(slot) = catalogs.entry(version) {
                let bytes = retained_bytes(db, version)?.ok_or_else(damaged_catalog)?;
                slot.insert(Snapshot::verify(bytes).ok_or_else(damaged_catalog)?);
            }

            let stored = catalogs.get(&version).ok_or_else(damaged_catalog)?;
            let verified = verify(row, number, &target, stored)?;
            self.verified.insert(number, verified);
        }

        let count: i64 = db.query_row(
            "SELECT count(*) FROM evaluator_assignments WHERE proposal=?",
            [review.id()],
            |row| row.get(0),
        )?;

        if count != self.verified.len() as i64 {
            return Err(damaged());
        }

        Ok(())
    }
}

fn verify(
    row: &Row<'_>,
    number: i64,
    target: &Target<'_>,
    stored: &Snapshot,
) -> Result<Verified, Error> {
    let decision = target.decision(stored).ok_or_else(damaged)?;

    if number != target.number
        || row.get_ref(1)? != ValueRef::Text(decision.id.as_bytes())
        || row.get_ref(2)? != ValueRef::Text(target.preparation.as_bytes())
        || row.get_ref(3)? != ValueRef::Blob(&decision.body)
    {
        return Err(damaged());
    }

    let entry = stored.select(target.interface).ok_or_else(damaged)?;
    let verified = Verified {
        id: decision.id,
        entry: entry.clone(),
        policy: POLICY_V1,
    };
    Ok(verified)
}

fn installed(db: &Connection) -> Result<bool, Error> {
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table'
         AND name IN ('check_catalogs','evaluator_assignments','assignment_links')",
        [],
        |row| row.get(0),
    )?;

    match tables {
        0 => Ok(false),
        3 => Ok(true),
        _ => Err(damaged()),
    }
}

// A new proposal has no links yet. Enforce the same bound when it
// compares its verified external bytes with a previous proposal's copy.
fn retained_bytes(db: &Connection, version: u32) -> Result<Option<Vec<u8>>, Error> {
    db.query_row(
        "SELECT CASE WHEN length(body)<=? THEN body END FROM check_catalogs WHERE version=?",
        (LIMIT as i64, version),
        |row| row.get::<_, Option<Vec<u8>>>(0),
    )
    .optional()?
    .map(|body| body.ok_or_else(damaged_catalog))
    .transpose()
}

pub(super) fn insert(
    tx: &Transaction<'_>,
    target: &Target<'_>,
    decision: &Decision,
    external: &Snapshot,
) -> Result<(), Error> {
    if decision.body.len() > journal::LIMIT {
        return Err(invalid(
            "Assignment exceeds the private journal record limit",
        ));
    }

    if !installed(tx)? {
        tx.execute_batch(
            "CREATE TABLE check_catalogs(
                version INTEGER PRIMARY KEY, body BLOB NOT NULL
             ) STRICT;
             CREATE TABLE evaluator_assignments(
                preparation TEXT PRIMARY KEY, proposal TEXT NOT NULL, number INTEGER NOT NULL,
                id TEXT NOT NULL UNIQUE, body BLOB NOT NULL, UNIQUE(proposal,number)
             ) STRICT;
             CREATE TABLE assignment_links(
                proposal TEXT NOT NULL, number INTEGER NOT NULL, id TEXT NOT NULL UNIQUE,
                PRIMARY KEY(proposal,number)
             ) STRICT;",
        )?;
    }

    let version = target.interface.catalog_version();

    if let Some(saved) = retained_bytes(tx, version)? {
        if saved != external.bytes {
            return Err(damaged_catalog());
        }
    } else {
        // Adding a different version must never silently repair a missing snapshot.
        let used: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM evaluator_assignments
             WHERE CASE WHEN length(body) > ? THEN 1
                  ELSE json_extract(CAST(body AS TEXT),'$.checks.catalog_version') IS ? END)",
            (journal::LIMIT as i64, version),
            |r| r.get(0),
        )?;
        if used
            || tx.execute(
                "INSERT INTO check_catalogs VALUES(?,?)",
                (version, &external.bytes),
            )? != 1
        {
            return Err(damaged_catalog());
        }
    }

    let proposal = &target.basis.source.proposal;
    let written = tx.execute(
        "INSERT INTO evaluator_assignments VALUES(?,?,?,?,?)",
        (
            target.preparation,
            proposal,
            target.number,
            &decision.id,
            &decision.body,
        ),
    )?;
    let linked = tx.execute(
        "INSERT INTO assignment_links VALUES(?,?,?)",
        (proposal, target.number, &decision.id),
    )?;

    if written != 1 || linked != 1 {
        return Err(damaged());
    }

    Ok(())
}

fn damaged_catalog() -> Error {
    invalid("Cannot verify the saved catalog. Preserve the private history")
}

fn damaged() -> Error {
    invalid("Cannot verify the saved assignment. Preserve the private history")
}
