//! The index can locate a journal but cannot authorize a launch. Reserve the
//! identity before the atomic freeze so even an interrupted submit is findable.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use super::super::store::{self, Store};
use super::{Error, invalid};

pub(super) struct Registry(Connection);

pub(super) struct Entry {
    pub id: String,
    pub out: PathBuf,
    pub provisional: bool,
}

fn read(row: &Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        out: PathBuf::from(row.get::<_, String>(1)?),
        provisional: row.get(2)?,
    })
}

impl Entry {
    pub fn open(&self, read_only: bool) -> Result<Store, Error> {
        let store = Store::open(&self.out, read_only)?;
        if store.out != self.out
            || store.journal.run_id != self.id
            || store.journal.managed.is_none()
        {
            return Err(invalid(
                "managed identity or destination mismatch. Preserve both stores",
            ));
        }
        Ok(store)
    }
}

impl Registry {
    pub fn open(home: &Path) -> Result<Self, Error> {
        let db = Connection::open_with_flags(
            home.join("runs.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS runs(
            id TEXT PRIMARY KEY, destination TEXT NOT NULL UNIQUE, provisional INTEGER NOT NULL
        ) STRICT;",
        )?;
        let registry = Self(db);
        for entry in registry.entries()?.into_iter().filter(|e| e.provisional) {
            // Only a provisional mapping could lack a frozen run by design.
            // Leave inaccessible or mismatched state visible and fail closed.
            if entry.open(true).is_ok() {
                registry.confirm(&entry.id)?;
            } else if let Ok((out, dir)) = store::paths(&entry.out)
                && out == entry.out
                && dir
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                registry.abort(&entry.id)?;
            }
        }
        Ok(registry)
    }

    pub fn entries(&self) -> Result<Vec<Entry>, Error> {
        let mut query = self
            .0
            .prepare("SELECT id,destination,provisional FROM runs ORDER BY rowid")?;
        Ok(query
            .query_map([], read)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn lookup(&self, id: &str) -> Result<Entry, Error> {
        self.0
            .query_row(
                "SELECT id,destination,provisional FROM runs WHERE id=?",
                [id],
                read,
            )
            .optional()?
            .ok_or_else(|| invalid("unknown managed run ID. Use tho list"))
    }

    pub fn find(&self, out: &str) -> Result<Option<Entry>, Error> {
        Ok(self
            .0
            .query_row(
                "SELECT id,destination,provisional FROM runs WHERE destination=?",
                [out],
                read,
            )
            .optional()?)
    }

    pub fn reserve(&self, out: &str) -> Result<String, Error> {
        let id = format!("run-{}", store::random_id(&self.0)?);
        self.0
            .execute("INSERT INTO runs VALUES (?,?,1)", (&id, out))?;
        Ok(id)
    }

    pub fn confirm(&self, id: &str) -> Result<(), Error> {
        if self
            .0
            .execute("UPDATE runs SET provisional=0 WHERE id=?", [id])?
            != 1
        {
            return Err(invalid("lost managed run mapping"));
        }
        Ok(())
    }

    pub fn abort(&self, id: &str) -> Result<(), Error> {
        self.0
            .execute("DELETE FROM runs WHERE id=? AND provisional=1", [id])?;
        Ok(())
    }
}
