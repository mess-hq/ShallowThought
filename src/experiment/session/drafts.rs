//! Private history of what a person asked. It shares the private home with
//! the run registry. Only the optional proposal journal involves the owner.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior};

use super::super::definition::agents::{Selection, Stored};
use super::super::service::{self, HomeAccess};
use super::super::{
    planning::{self, review::Standing},
    store,
};
use super::{Brief, Error, invalid};

const DATABASE: &str = "drafts.sqlite3";
// Protocol 18 cannot see the qualification hold. Only the first isolated
// grant upgrades an idle format 8 home, in its admission transaction.
pub(in crate::experiment) const QUALIFICATION_FORMAT: i64 = 9;
pub(in crate::experiment) const EXPERIMENT_FORMAT: i64 = 10;
// Do not let a profiling-only service take over a paired comparison.
pub(in crate::experiment) const PAIRED_FORMAT: i64 = 11;
pub(in crate::experiment) const FORMAT: i64 = PAIRED_FORMAT;
const COLUMNS: &str =
    "id,revision,question,context,review_required,directory,origin,origin_path,origin_sha256";

/// A committed brief and the local identity that finds it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::experiment) struct Draft {
    pub id: String,
    pub brief: Brief,
    /// Where the question was first asked. Shown when it is reopened from
    /// somewhere else and never copied into a reusable file.
    pub directory: Option<String>,
    /// The directory itself, without inspecting any project contents. V1
    /// drafts know only a path, never infer this from a later checkout.
    pub directory_id: Option<String>,
    pub origin: Origin,
    pub revision: i64,
}

/// Who wrote the first revision. Later changes are made at the prompt and
/// leave it as it was.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Origin {
    /// Typed at the prompt or given as the argument.
    Typed,
    /// Read from a reusable file, whose words may be someone else's.
    File {
        /// As it was opened. Kept private, like [`Draft::directory`].
        path: Option<String>,
        /// Of the bytes that were read.
        sha256: String,
    },
}

impl Origin {
    fn columns(&self) -> (&'static str, Option<&str>, Option<&str>) {
        match self {
            Self::Typed => ("typed", None, None),
            Self::File { path, sha256 } => ("file", path.as_deref(), Some(sha256)),
        }
    }

    fn read(row: &Row<'_>) -> Result<Self, Error> {
        let kind: String = row.get(6)?;

        match (kind.as_str(), row.get(8)?) {
            ("typed", None) => Ok(Self::Typed),
            ("file", Some(sha256)) => Ok(Self::File {
                path: row.get(7)?,
                sha256,
            }),
            _ => Err(invalid("a draft has an origin this tho does not know")),
        }
    }
}

/// Session details kept beside a draft and out of its brief.
pub(in crate::experiment) struct Local<'a> {
    pub directory: Option<&'a Path>,
    pub greeting: &'a str,
}

pub(in crate::experiment) struct Drafts {
    home: PathBuf,
}

impl Drafts {
    /// `home` need not exist. Only [`Self::create`] makes it.
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    /// The latest committed revision. A draft can change and keeps no
    /// history, so whatever plans from it copies the brief into its own
    /// record first, as the [`Brief::definition`] bytes and their SHA-256.
    /// The ID only says where that copy came from.
    pub fn load(&self, id: &str) -> Result<Draft, Error> {
        let unknown = || invalid(format!("no draft {id} in this private home"));
        let db = self.history()?.ok_or_else(unknown)?;
        read(&db, id)?.ok_or_else(unknown)
    }

    /// Most recently changed first. An unreadable row is an error rather
    /// than a gap.
    pub fn recent(&self, limit: u32) -> Result<Vec<Draft>, Error> {
        let Some(db) = self.history()? else {
            return Ok(Vec::new());
        };
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS},{} FROM drafts ORDER BY updated_ms DESC, rowid DESC LIMIT ?",
            directory_column(&db)?
        ))?;
        let rows = query.query_map([limit], |row| Ok(draft(row)))?;
        rows.map(|row| row?).collect()
    }

    /// The greeting of the last session that saved something.
    pub fn greeting(&self) -> Result<Option<String>, Error> {
        let Some(db) = self.history()? else {
            return Ok(None);
        };
        Ok(db
            .query_row("SELECT greeting FROM session", [], |row| row.get(0))
            .optional()?)
    }

    pub fn create(
        &self,
        brief: &Brief,
        origin: &Origin,
        local: &Local<'_>,
    ) -> Result<Draft, Error> {
        self.create_with(
            brief,
            origin,
            local,
            Selection::initial(&self.home, None).as_ref(),
        )
    }

    pub fn create_with(
        &self,
        brief: &Brief,
        origin: &Origin,
        local: &Local<'_>,
        selected: Option<&Selection>,
    ) -> Result<Draft, Error> {
        let mut db = self.writable()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx)?;
        let id = format!("draft-{}", store::random_id(&tx)?);
        let now = now()?;
        let (kind, path, sha256) = origin.columns();
        let root = local
            .directory
            .and_then(|p| p.symlink_metadata().ok())
            .filter(|m| m.is_dir())
            .map(|m| directory_id(&m));
        tx.execute(
            "INSERT INTO drafts(id,revision,question,context,review_required,directory,
                origin,origin_path,origin_sha256,created_ms,updated_ms,directory_id)
             VALUES (?1,1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10)",
            (
                &id,
                brief.question(),
                brief.context(),
                brief.review_required(),
                local.directory.and_then(Path::to_str),
                kind,
                path,
                sha256,
                now,
                root,
            ),
        )?;

        if let Some(selected) = selected {
            Stored::write(&tx, &id, selected)?;
        }

        remember(&tx, local.greeting)?;
        let saved = read(&tx, &id)?.ok_or_else(|| invalid("the draft was not stored"))?;
        tx.commit()?;
        Ok(saved)
    }

    /// Replaces the revision the caller last saw. Returns `None`, and changes
    /// nothing, if another terminal has committed a newer one. An error is as
    /// harmless if the approval this retires is not the one the caller saw.
    pub fn save(
        &self,
        seen: &Draft,
        brief: &Brief,
        standing: &Standing,
        local: &Local<'_>,
    ) -> Result<Option<Draft>, Error> {
        let missing = || invalid("this draft is no longer in the private home");
        let mut db = self.writable()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx)?;

        if read(&tx, &seen.id)?.ok_or_else(missing)?.revision != seen.revision {
            return Ok(None);
        }

        standing.check(&tx, &seen.id)?;
        tx.execute(
            "UPDATE drafts SET revision=revision+1,question=?,context=?,review_required=?,updated_ms=?
             WHERE id=?",
            (
                brief.question(),
                brief.context(),
                brief.review_required(),
                now()?,
                &seen.id,
            ),
        )?;
        let saved = read(&tx, &seen.id)?.ok_or_else(missing)?;
        remember(&tx, local.greeting)?;
        tx.commit()?;
        Ok(Some(saved))
    }

    // Reading creates neither the home nor the database.
    pub(in crate::experiment) fn history(&self) -> Result<Option<Connection>, Error> {
        let Some(home) = service::home_at(&self.home, HomeAccess::Inspect)? else {
            return Ok(None);
        };

        if !present(&home)? {
            return Ok(None);
        }

        // SQLite may need to finish rolling back an interrupted commit, so
        // ask for write access. A read-only file still opens for reading.
        let db = connect(&home, OpenFlags::empty())?;
        Ok((format(&db)? != 0).then_some(db))
    }

    fn writable(&self) -> Result<Connection, Error> {
        let home = service::home_at(&self.home, HomeAccess::Manage)?
            .ok_or_else(|| invalid("cannot create the private home"))?;
        present(&home)?;
        connect(&home, OpenFlags::SQLITE_OPEN_CREATE)
    }
}

/// Recognizes a complete draft ID.
pub(in crate::experiment) fn draft_id(text: &str) -> Option<&str> {
    let id = text.strip_prefix("draft-")?;
    (id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
    .then_some(text)
}

fn present(home: &Path) -> Result<bool, Error> {
    match home.join(DATABASE).symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err(invalid(format!(
            "{DATABASE} in the private home is not a regular file"
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn connect(home: &Path, extra: OpenFlags) -> Result<Connection, Error> {
    Ok(Connection::open_with_flags(
        home.join(DATABASE),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW | extra,
    )?)
}

// Zero is a file whose first commit never happened.
fn format(db: &Connection) -> Result<i64, Error> {
    let format = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if !(0..=FORMAT).contains(&format) {
        return Err(invalid(
            "a newer tho wrote these drafts. Open them with that version",
        ));
    }

    Ok(format)
}

pub(in crate::experiment) fn directory_id(meta: &std::fs::Metadata) -> String {
    format!("{:016x}{:016x}", meta.dev(), meta.ino())
}

fn directory_column(db: &Connection) -> Result<&'static str, Error> {
    Ok(if format(db)? == 1 {
        "NULL"
    } else {
        "directory_id"
    })
}

// Upgrade under the caller's immediate transaction, never on inspection.
pub(in crate::experiment) fn prepare(db: &Connection) -> Result<(), Error> {
    if format(db)? == 0 {
        db.execute_batch(
            "CREATE TABLE drafts(
                id TEXT PRIMARY KEY, revision INTEGER NOT NULL,
                question TEXT NOT NULL, context TEXT, review_required INTEGER NOT NULL,
                directory TEXT,
                origin TEXT NOT NULL CHECK(origin IN ('typed','file')),
                origin_path TEXT,
                origin_sha256 TEXT CHECK((origin='file') = (origin_sha256 IS NOT NULL)),
                created_ms INTEGER NOT NULL, updated_ms INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE session(one INTEGER PRIMARY KEY CHECK(one=1), greeting TEXT NOT NULL) STRICT;
            PRAGMA user_version=1;",
        )?;
    }

    if format(db)? == 1 {
        // The proposal journal owns its tables. Both arrive with format 2.
        db.execute_batch("ALTER TABLE drafts ADD COLUMN directory_id TEXT;")?;
        planning::migrate(db)?;
        db.execute_batch("PRAGMA user_version=2;")?;
    }

    // A protocol 8 owner may still be writing a planning reply. Its
    // recovery path cannot open format 3. Ordinary draft writes already
    // fit format 2, so defer the upgrade until the held request settles.
    if format(db)? == 2 && !planning::held(db)? {
        planning::review::migrate(db)?;
        db.execute_batch("PRAGMA user_version=3;")?;
    }

    // Protocol 9 admits requests without naming the latest, so format 4 has
    // to refuse it. Its busy owner still settles in format 3, whichever kind
    // of call it holds. Nobody can admit another request until then.
    if format(db)? == 3 && planning::idle(db)? {
        planning::track(db)?;
        db.execute_batch("PRAGMA user_version=4;")?;
    }

    // Protocol 10 can settle its own intent, but cannot enforce methodology
    // review. Keep its busy home readable until the first idle write.
    if format(db)? == 4 && planning::idle(db)? {
        db.execute_batch("PRAGMA user_version=5;")?;
    }

    // Protocol 11 would not see an outstanding round in the shared slot.
    // Its busy home stays readable until the first idle write.
    if format(db)? == 5 && planning::idle(db)? {
        planning::review::perspectives::migrate(db)?;
        db.execute_batch("PRAGMA user_version=6;")?;
    }

    // Protocol 12 cannot see preparations. Format 7 owners update only
    // the preparation, so wait for an idle slot before tracking it separately.
    if matches!(format(db)?, 6 | 7) && planning::idle(db)? {
        planning::review::evaluator::migrate(db)?;
        db.execute_batch("PRAGMA user_version=8;")?;
    }

    Ok(())
}

fn remember(db: &Connection, greeting: &str) -> Result<(), Error> {
    db.execute("INSERT OR REPLACE INTO session VALUES (1,?)", [greeting])?;
    Ok(())
}

pub(in crate::experiment) fn read(db: &Connection, id: &str) -> Result<Option<Draft>, Error> {
    db.query_row(
        &format!(
            "SELECT {COLUMNS},{} FROM drafts WHERE id=?",
            directory_column(db)?
        ),
        [id],
        |row| Ok(draft(row)),
    )
    .optional()?
    .transpose()
}

// SQLite stores signed integers.
fn now() -> Result<i64, Error> {
    i64::try_from(store::now_ms()?).map_err(|_| invalid("the system clock is out of range"))
}

fn draft(row: &Row<'_>) -> Result<Draft, Error> {
    let context: Option<String> = row.get(3)?;
    Ok(Draft {
        id: row.get(0)?,
        revision: row.get(1)?,
        brief: Brief::stored(row.get(2)?, context, row.get(4)?)?,
        directory: row.get(5)?,
        directory_id: row.get(9)?,
        origin: Origin::read(row)?,
    })
}

#[cfg(test)]
mod tests;
