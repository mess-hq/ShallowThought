//! Draft preferences have their own revision. Updating one never edits a
//! brief, retires an approval or supplies a new methodology assessment.

use std::ffi::OsStr;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{Conflicts, Error, Need, Original, Preferences, Role, Selection, invalid};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::experiment) struct Stored {
    pub(super) revision: i64,
    pub selection: Option<Selection>,
}

impl Stored {
    pub fn read(db: &Connection, draft: &str) -> Result<Self, Error> {
        let exists = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='draft_agents')",
            [],
            |row| row.get::<_, bool>(0),
        )?;

        if !exists {
            return Ok(Self::default());
        }

        let row = db
            .query_row(
                "SELECT revision,settings FROM draft_agents WHERE draft=?",
                [draft],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((revision, text)) = row else {
            return Ok(Self::default());
        };
        let selected: Selection = serde_json::from_str(&text)
            .map_err(|_| invalid("this draft has unreadable agent settings"))?;
        selected.validate()?;

        if revision < 1 || selected.agents.is_empty() || serde_json::to_string(&selected)? != text {
            return Err(invalid("this draft has inconsistent agent settings"));
        }

        Ok(Self {
            revision,
            selection: Some(selected),
        })
    }

    /// Called only from the immediate transaction creating or updating a draft.
    pub fn write(db: &Connection, draft: &str, selected: &Selection) -> Result<(), Error> {
        selected.validate()?;

        if selected.agents.is_empty() {
            return Err(invalid("select a profile first"));
        }

        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS draft_agents(
                draft TEXT PRIMARY KEY REFERENCES drafts(id),
                revision INTEGER NOT NULL, settings TEXT NOT NULL
            ) STRICT;",
        )?;
        db.execute(
            "INSERT INTO draft_agents VALUES (?,1,?)
             ON CONFLICT(draft) DO UPDATE SET revision=revision+1,settings=excluded.settings",
            (draft, serde_json::to_string(selected)?),
        )?;
        Ok(())
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The settings writer distinguishes a draft override from a remembered choice"
    )
)]
pub(in crate::experiment) enum Scope {
    Investigation,
    Remember(Conflicts),
}

pub(in crate::experiment) struct DraftSettings {
    pub draft: String,
    stored: Stored,
    pub preferences: Preferences,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Per-draft agent selection remains independent of the CLI"
    )
)]
impl DraftSettings {
    pub fn load(home: &Path, db: &Connection, draft: &str) -> Result<Self, Error> {
        let mut preferences = Preferences::load(home)?;
        let stored = Stored::read(db, draft)?;
        preferences.use_saved(stored.selection.as_ref());
        Ok(Self {
            draft: draft.into(),
            stored,
            preferences,
        })
    }

    pub fn preview(
        home: &Path,
        db: &Connection,
        draft: &str,
        need: Need,
        path: &OsStr,
    ) -> Result<Self, Error> {
        let mut current = Self::load(home, db, draft)?;
        current.preferences.resolve_single(need, path)?;
        Ok(current)
    }

    /// The pool for one research round. Client and owner resolve it alike,
    /// so an adopted default is what the person saw.
    pub fn research(home: &Path, db: &Connection, draft: &str) -> Result<Self, Error> {
        let mut current = Self::load(home, db, draft)?;
        current.preferences.adopt_pool();
        Ok(current)
    }

    /// Why nobody can plan here, if setup could supply an agent. A planner
    /// saved with the draft needs a person to replace it, and unusable
    /// settings need a repair. Neither is setup's to offer.
    pub fn unequipped(home: &Path, db: &Connection, draft: &str, path: &OsStr) -> Option<String> {
        if Original::absent(home).ok()? {
            return Some("No planning agent yet.".into());
        }

        let current = Self::load(home, db, draft).ok()?;
        let saved = current.stored.selection.as_ref();

        if saved.is_some_and(|s| s.roles.planner.is_some())
            || !current.preferences.choices(path).is_empty()
        {
            return None;
        }

        let reason = current.preferences.ready(Role::Planner, path).err()?;
        Some(format!("No planning agent can start here. {reason}."))
    }

    /// Only the client knows which login directories it can use. If no
    /// assignment exists, bind the disclosed name from the current catalog.
    /// The owner then checks the complete settings and launch digests.
    pub fn confirmed(
        home: &Path,
        db: &Connection,
        draft: &str,
        need: Need,
        profile: &str,
    ) -> Result<Self, Error> {
        let mut current = Self::load(home, db, draft)?;

        if current.preferences.needs_planner(need) {
            current
                .preferences
                .choose(Role::Planner, Some(profile.into()))?;
        }

        Ok(current)
    }

    /// Whether both reads saw one draft revision and one private file. An
    /// edit that was undone still changed what a person was reading.
    pub fn same_source(&self, other: &Self) -> bool {
        self.draft == other.draft
            && self.stored == other.stored
            && self.preferences.digest() == other.preferences.digest()
    }

    fn needs_pin(&self) -> bool {
        self.stored.selection.as_ref() != Some(&self.preferences.selected)
            && self.preferences.selected.validate().is_ok()
    }

    /// Pin newly resolved assignments at admission. The conditional
    /// review must see the same revision, including for a partial copy.
    pub fn revision(&self) -> i64 {
        self.stored
            .revision
            .saturating_add(i64::from(self.needs_pin()))
    }

    pub fn pin(&self, db: &Connection) -> Result<(), Error> {
        if self.needs_pin() {
            Stored::write(db, &self.draft, &self.preferences.selected)?;
        }

        Ok(())
    }

    /// Serialize competing terminals before the last comparison. No prompt
    /// is shown while a database transaction or file lock is held.
    pub fn save(&self, db: &mut Connection, scope: Scope) -> Result<(), Error> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

        if Stored::read(&tx, &self.draft)? != self.stored {
            return Err(invalid("draft agent settings changed. Preview again"));
        }

        Stored::write(&tx, &self.draft, &self.preferences.selected)?;

        match scope {
            Scope::Investigation => {
                self.preferences.original.text()?;
            }
            Scope::Remember(conflicts) => self.preferences.save_defaults(conflicts)?,
        }

        tx.commit().map_err(|_| invalid("could not confirm the settings commit. Inspect the draft and private defaults before retrying"))
    }
}
