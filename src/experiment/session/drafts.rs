//! Private history of what a person asked. It shares the private home with
//! the run registry and nothing else. No owner or lock on a run is involved.

use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior};

use super::super::service::{self, HomeAccess};
use super::super::store;
use super::{Brief, Error, invalid};

const DATABASE: &str = "drafts.sqlite3";
const FORMAT: i64 = 1;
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
    pub origin: Origin,
    revision: i64,
}

/// Who wrote the first revision. Later changes are made at the prompt and
/// leave it as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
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
pub(super) struct Local<'a> {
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
            "SELECT {COLUMNS} FROM drafts ORDER BY updated_ms DESC, rowid DESC LIMIT ?"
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
        let mut db = self.writable()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx)?;
        let id = format!("draft-{}", store::random_id(&tx)?);
        let now = now()?;
        let (kind, path, sha256) = origin.columns();
        tx.execute(
            "INSERT INTO drafts(id,revision,question,context,review_required,directory,
                origin,origin_path,origin_sha256,created_ms,updated_ms)
             VALUES (?1,1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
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
            ),
        )?;
        remember(&tx, local.greeting)?;
        let saved = read(&tx, &id)?.ok_or_else(|| invalid("the draft was not stored"))?;
        tx.commit()?;
        Ok(saved)
    }

    /// Replaces the revision the caller last saw. Returns `None`, and changes
    /// nothing, if another terminal has committed a newer one.
    pub fn save(
        &self,
        seen: &Draft,
        brief: &Brief,
        local: &Local<'_>,
    ) -> Result<Option<Draft>, Error> {
        let mut db = self.writable()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx)?;
        let changed = tx.execute(
            "UPDATE drafts SET revision=revision+1,question=?,context=?,review_required=?,updated_ms=?
             WHERE id=? AND revision=?",
            (
                brief.question(),
                brief.context(),
                brief.review_required(),
                now()?,
                &seen.id,
                seen.revision,
            ),
        )?;
        let current = read(&tx, &seen.id)?
            .ok_or_else(|| invalid("this draft is no longer in the private home"))?;

        if changed == 0 {
            return Ok(None);
        }

        remember(&tx, local.greeting)?;
        tx.commit()?;
        Ok(Some(current))
    }

    // Reading creates neither the home nor the database.
    fn history(&self) -> Result<Option<Connection>, Error> {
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
pub(super) fn draft_id(text: &str) -> Option<&str> {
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

fn prepare(db: &Connection) -> Result<(), Error> {
    if format(db)? == 0 {
        db.execute_batch(&format!(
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
            PRAGMA user_version={FORMAT};"
        ))?;
    }

    Ok(())
}

fn remember(db: &Connection, greeting: &str) -> Result<(), Error> {
    db.execute("INSERT OR REPLACE INTO session VALUES (1,?)", [greeting])?;
    Ok(())
}

fn read(db: &Connection, id: &str) -> Result<Option<Draft>, Error> {
    db.query_row(
        &format!("SELECT {COLUMNS} FROM drafts WHERE id=?"),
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
        brief: Brief::new(&row.get::<_, String>(2)?, context.as_deref(), row.get(4)?)?,
        directory: row.get(5)?,
        origin: Origin::read(row)?,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const LOCAL: Local<'static> = Local {
        directory: None,
        greeting: "hello",
    };

    fn brief(question: &str) -> Brief {
        Brief::new(question, None, false).unwrap()
    }

    #[test]
    fn reading_creates_nothing_and_the_first_save_creates_a_private_home() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let drafts = Drafts::new(home.clone());
        assert!(drafts.recent(5).unwrap().is_empty());
        assert!(drafts.greeting().unwrap().is_none());
        let absent = format!("draft-{}", "0".repeat(32));
        assert!(
            drafts
                .load(&absent)
                .unwrap_err()
                .to_string()
                .contains(&absent)
        );
        assert!(!home.exists());

        let draft = drafts
            .create(&brief("Why?"), &Origin::Typed, &LOCAL)
            .unwrap();
        assert_eq!(draft_id(&draft.id), Some(&*draft.id));
        assert_eq!(drafts.load(&draft.id).unwrap(), draft);
        assert_eq!(drafts.greeting().unwrap().as_deref(), Some("hello"));
        assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        // An existing home without drafts stays as it was.
        let empty = root.path().join("empty");
        fs::create_dir(&empty).unwrap();
        fs::set_permissions(&empty, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(Drafts::new(empty.clone()).recent(5).unwrap().is_empty());
        assert!(empty.read_dir().unwrap().next().is_none());
    }

    #[test]
    fn a_stale_edit_never_replaces_a_newer_one() {
        let root = tempfile::tempdir().unwrap();
        let drafts = Drafts::new(root.path().join("home"));
        let first = drafts
            .create(&brief("one"), &Origin::Typed, &LOCAL)
            .unwrap();
        let other = drafts
            .create(&brief("other"), &Origin::Typed, &LOCAL)
            .unwrap();
        let newer = drafts.save(&first, &brief("two"), &LOCAL).unwrap().unwrap();
        assert!(
            drafts
                .save(&first, &brief("stale"), &LOCAL)
                .unwrap()
                .is_none()
        );
        assert_eq!(drafts.load(&first.id).unwrap(), newer);
        assert_eq!(newer.brief, brief("two"));
        assert_eq!(drafts.load(&other.id).unwrap(), other);
        assert!(
            drafts
                .save(&newer, &brief("three"), &LOCAL)
                .unwrap()
                .is_some()
        );
        let recent = drafts.recent(1).unwrap();
        assert_eq!(recent.len(), 1);
    }

    #[test]
    fn where_a_draft_began_stays_with_it_and_must_be_known() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let drafts = Drafts::new(home.clone());
        let file = Origin::File {
            path: Some("research/why.toml".into()),
            sha256: "0".repeat(64),
        };
        let typed = drafts
            .create(&brief("one"), &Origin::Typed, &LOCAL)
            .unwrap();
        let opened = drafts.create(&brief("two"), &file, &LOCAL).unwrap();
        assert_eq!((&typed.origin, &opened.origin), (&Origin::Typed, &file));
        assert_eq!(drafts.load(&opened.id).unwrap(), opened);
        let edited = drafts
            .save(&opened, &brief("three"), &LOCAL)
            .unwrap()
            .unwrap();
        assert_eq!(edited.origin, file);
        assert_eq!(drafts.recent(1).unwrap()[0].origin, file);

        // A file without a digest, or a kind from elsewhere, is not a gap.
        let db = Connection::open(home.join(DATABASE)).unwrap();
        let set = |sql: &str| db.execute(sql, [&typed.id]);
        assert!(set("UPDATE drafts SET origin='file' WHERE id=?").is_err());
        assert!(set("UPDATE drafts SET origin='pasted' WHERE id=?").is_err());
        db.pragma_update(None, "ignore_check_constraints", true)
            .unwrap();
        set("UPDATE drafts SET origin='pasted' WHERE id=?").unwrap();
        let error = drafts.load(&typed.id).unwrap_err().to_string();
        assert!(error.contains("origin"), "{error}");
        assert!(drafts.recent(5).is_err());
        assert_eq!(drafts.load(&opened.id).unwrap().origin, file);
    }

    #[test]
    fn unusable_storage_is_reported_without_the_question() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let drafts = Drafts::new(home.clone());
        let saved = drafts
            .create(&brief("secret"), &Origin::Typed, &LOCAL)
            .unwrap();

        let refused = |expected: &str| {
            for error in [
                drafts
                    .create(&brief("secret"), &Origin::Typed, &LOCAL)
                    .unwrap_err(),
                drafts.save(&saved, &brief("secret"), &LOCAL).unwrap_err(),
            ] {
                let error = error.to_string();
                assert!(
                    error.contains(expected) && !error.contains("secret"),
                    "{error}"
                );
            }
        };

        fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
        refused("0700");
        assert!(drafts.load(&saved.id).is_err());
        // Recorded history stays readable when the home is locked down.
        fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(drafts.load(&saved.id).unwrap(), saved);
        refused("0700");
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();

        let file = home.join(DATABASE);
        let db = Connection::open(&file).unwrap();
        db.pragma_update(None, "user_version", 9).unwrap();
        drop(db);
        refused("newer tho");
        fs::write(&file, "damaged").unwrap();
        assert!(drafts.recent(5).is_err());
        refused("database");
        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink("elsewhere", &file).unwrap();
        refused("regular file");
        assert!(!home.join("elsewhere").exists());
    }
}
