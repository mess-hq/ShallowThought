//! The index can locate a journal but cannot authorize a launch. Reserve the
//! identity before the atomic freeze so even an interrupted submit is findable.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row};

use super::super::store::{self, Store};
use super::{Error, invalid};

const DATABASE: &str = "runs.sqlite3";

pub(super) struct Registry {
    db: Connection,
    _snapshot: Option<tempfile::TempDir>,
}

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
        self.verify(&store)?;
        Ok(store)
    }

    pub fn verify(&self, store: &Store) -> Result<(), Error> {
        if store.out != self.out
            || store.journal.run_id != self.id
            || store.journal.managed.is_none()
        {
            return Err(invalid(
                "managed identity or destination mismatch. Preserve both stores",
            ));
        }

        Ok(())
    }
}

impl Registry {
    // Caller holds the home lock shared. No schema setup or reservation repair.
    pub fn history(home: &Path) -> Result<Option<Self>, Error> {
        match home.join(DATABASE).symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(invalid("invalid experiment history")),
            Err(e) => return Err(e.into()),
        }

        let (db, snapshot) = store::open_database(home, DATABASE, true, true)?;
        Ok(Some(Self {
            db,
            _snapshot: snapshot,
        }))
    }

    pub fn open(home: &Path) -> Result<Self, Error> {
        let db = Connection::open_with_flags(
            home.join(DATABASE),
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS runs(
            id TEXT PRIMARY KEY, destination TEXT NOT NULL UNIQUE, provisional INTEGER NOT NULL
        ) STRICT;",
        )?;
        let registry = Self {
            db,
            _snapshot: None,
        };

        for entry in registry.entries()?.into_iter().filter(|e| e.provisional) {
            // Only a provisional mapping could lack a frozen run by design.
            // Leave inaccessible or mismatched state visible and fail closed.
            if entry.open(true).is_ok() {
                registry.confirm(&entry)?;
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
            .db
            .prepare("SELECT id,destination,provisional FROM runs ORDER BY rowid")?;
        Ok(query
            .query_map([], read)?
            .collect::<rusqlite::Result<_>>()?)
    }

    // Seek from the last ID instead of counting past newer submissions.
    // Only discovery is paged. Recovery and admission must see every entry.
    pub fn page(
        &self,
        limit: u16,
        before: Option<&str>,
    ) -> Result<(Vec<Entry>, Option<String>), Error> {
        if !(1..=super::MAX_LIST_LIMIT).contains(&limit) {
            return Err(invalid("list limit out of range"));
        }

        let through = match before {
            None => i64::MAX,
            Some(id) => self
                .db
                .query_row("SELECT rowid FROM runs WHERE id=?", [id], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?
                .ok_or_else(|| invalid("unknown run ID for --before. Use tho list"))?
                .checked_sub(1)
                .ok_or_else(|| invalid("invalid registry position"))?,
        };
        let mut query = self.db.prepare(
            "SELECT id,destination,provisional FROM runs WHERE rowid<=? ORDER BY rowid DESC LIMIT ?",
        )?;
        let mut entries = query
            .query_map((through, limit + 1), read)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // One extra index row tells the client when to offer another page.
        let next = if entries.len() > usize::from(limit) {
            entries.pop();
            entries.last().map(|entry| entry.id.clone())
        } else {
            None
        };
        Ok((entries, next))
    }

    pub fn lookup(&self, id: &str) -> Result<Entry, Error> {
        self.db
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
            .db
            .query_row(
                "SELECT id,destination,provisional FROM runs WHERE destination=?",
                [out],
                read,
            )
            .optional()?)
    }

    pub fn reserve(&self, out: &str) -> Result<Entry, Error> {
        let id = format!("run-{}", store::random_id(&self.db)?);
        self.db
            .execute("INSERT INTO runs VALUES (?,?,1)", (&id, out))?;
        Ok(Entry {
            id,
            out: out.into(),
            provisional: true,
        })
    }

    pub fn confirm(&self, entry: &Entry) -> Result<(), Error> {
        if entry.provisional
            && self.db.execute(
                "UPDATE runs SET provisional=0 WHERE id=? AND destination=? AND provisional=1",
                (&entry.id, entry.out.to_str()),
            )? != 1
        {
            return Err(invalid("lost managed run mapping"));
        }

        Ok(())
    }

    // A failed reopen can leave a frozen run provisional in this very
    // daemon. Restart may discard a missing provisional entry, so confirm
    // the verified mapping before any control, publication or dispatch.
    pub fn open_owned(&self, entry: &Entry) -> Result<Store, Error> {
        let store = entry.open(false)?;
        store.verify_owner()?;
        self.confirm(entry)?;
        Ok(store)
    }

    pub fn abort(&self, id: &str) -> Result<(), Error> {
        self.db
            .execute("DELETE FROM runs WHERE id=? AND provisional=1", [id])?;
        Ok(())
    }
}
