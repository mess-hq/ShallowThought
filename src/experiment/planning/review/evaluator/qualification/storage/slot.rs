//! The socket protocol protects connected clients. The journal version
//! protects the shared slot after a restart with an older executable.

use super::super::super::invalid;
use super::{Error, Result, previous, require};
use crate::experiment::{execution::Mode, session::drafts::QUALIFICATION_FORMAT};
use rusqlite::{Connection, Transaction};

pub(super) fn create(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE simulations(
            id TEXT PRIMARY KEY, preparation TEXT NOT NULL, held INTEGER NOT NULL,
            body BLOB NOT NULL, sha256 TEXT NOT NULL, bundle BLOB
         ) STRICT;
         CREATE UNIQUE INDEX one_simulation ON simulations(held) WHERE held=1;
         CREATE TABLE reservations(
            attempt TEXT PRIMARY KEY, grant_id TEXT NOT NULL, position INTEGER NOT NULL,
            preparation TEXT NOT NULL, claim_sha256 TEXT NOT NULL,
            UNIQUE(grant_id,position)
         ) STRICT;
         CREATE TABLE simulation_slot(
            one INTEGER PRIMARY KEY CHECK(one=1), id TEXT NOT NULL, sha256 TEXT NOT NULL
         ) STRICT;",
    )
}

fn format(db: &Connection) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

pub(super) fn protect(tx: &Transaction<'_>, mode: Mode) -> Result<()> {
    if mode == Mode::Isolated {
        let version = format(tx)?;
        require(version >= 8, "upgrade the idle preparation journal first")?;

        if version < QUALIFICATION_FORMAT {
            tx.pragma_update(None, "user_version", QUALIFICATION_FORMAT)?;
        }
    }

    Ok(())
}

pub(super) fn compatible(db: &Connection, mode: Mode) -> rusqlite::Result<bool> {
    Ok(mode != Mode::Isolated || format(db)? >= QUALIFICATION_FORMAT)
}

pub(in super::super) fn installed(db: &Connection) -> std::result::Result<bool, Error> {
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table'
         AND name IN ('simulations','simulation_slot','reservations')",
        [],
        |r| r.get(0),
    )?;

    match tables {
        0 if format(db)? < QUALIFICATION_FORMAT => Ok(false),
        3 => Ok(true),
        _ => Err(invalid("incomplete qualification journal")),
    }
}

/// Damage to a closed grant for another preparation must not look like a
/// free slot. Recheck the frozen settlements without loading any catalog.
pub(in super::super::super) fn held(db: &Connection) -> std::result::Result<bool, Error> {
    if !installed(db)? {
        return Ok(false);
    }

    let held: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM simulation_slot) OR EXISTS(SELECT 1 FROM simulations WHERE held<>0)
            OR EXISTS(SELECT 1 FROM reservations r LEFT JOIN simulations q
                      ON q.id=r.grant_id AND r.preparation=q.preparation WHERE q.id IS NULL)",
        [],
        |r| r.get(0),
    )?;

    if held || format(db)? < QUALIFICATION_FORMAT {
        return Ok(held);
    }

    let damaged = || invalid("cannot verify prior qualification settlements");
    let mut rows = db.prepare("SELECT DISTINCT preparation FROM simulations")?;
    let mut found = false;

    for row in rows.query_map([], |r| r.get::<_, String>(0))? {
        previous(db, &row?)
            .map_err(|_| damaged())?
            .ok_or_else(damaged)?;
        found = true;
    }

    if !found {
        return Err(damaged());
    }

    Ok(false)
}
