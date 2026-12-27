//! The head identifies the admitted work. Preserve its settled digest
//! independently too, so loss of the replies cannot look like cancellation.

use rusqlite::{Connection, Transaction};

use super::{Error, Record, damaged};

pub(super) fn save(tx: &Transaction<'_>, record: &Record, sha: &str) -> Result<(), Error> {
    if record.version != 3 || record.held() {
        return Ok(());
    }

    // Only new preparations need this table. Older homes, including
    // read-only copies, retain the exact v1 and v2 evidence format.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS preparation_outcomes(
            id TEXT PRIMARY KEY, sha256 TEXT NOT NULL
        ) STRICT;",
    )?;
    tx.execute(
        "INSERT INTO preparation_outcomes(id,sha256) VALUES(?,?)",
        (&record.inputs.id, sha),
    )?;
    Ok(())
}

pub(super) fn verify(db: &Connection, record: &Record, sha: &str) -> Result<(), Error> {
    let valid = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM preparation_outcomes WHERE id=? AND sha256=?)",
        (&record.inputs.id, sha),
        |row| row.get::<_, bool>(0),
    )?;

    if valid { Ok(()) } else { Err(damaged()) }
}
