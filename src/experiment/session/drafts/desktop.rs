//! A single desktop bookmark alongside the existing drafts. An unrelated
//! CLI draft must never become the editor's autosave destination.

use super::{
    Brief, Connection, Draft, Drafts, Error, OptionalExtension, Origin, Standing,
    TransactionBehavior, draft_id, invalid, planning, prepare, read, write,
};

#[derive(PartialEq, Eq)]
pub(in crate::experiment) struct Cursor {
    pub draft: Draft,
    pub text: String,
    pub request: Option<String>,
}

impl Cursor {
    pub fn load(drafts: &Drafts) -> Result<Option<Self>, Error> {
        let Some(mut db) = drafts.history()? else {
            return Ok(None);
        };
        let tx = db.transaction()?;
        Self::read(&tx)
    }

    /// Commit the text and the pointer together. Brief normalizes surrounding
    /// whitespace and cannot represent an empty editor. Preserve those edits
    /// locally without changing the canonical brief contract.
    pub fn save(drafts: &Drafts, seen: Option<&Self>, text: &str) -> Result<Option<Self>, Error> {
        if text.len() > super::super::brief::TEXT_LIMIT {
            return Err(invalid("Use at most 4,096 UTF-8 bytes for a question."));
        }

        let brief = (!text.trim().is_empty())
            .then(|| Brief::new(text, None, false))
            .transpose()?;

        if seen.is_none() && brief.is_none() {
            return Ok(None);
        }

        let mut db = drafts.writable()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        prepare(&tx)?;
        Self::check(&tx, seen)?;

        let draft = match (seen, brief) {
            (None, Some(brief)) => write::insert(&tx, &brief, &Origin::Typed, None, None)?,
            (Some(old), brief) if old.request.is_none() => {
                let brief = brief.as_ref().unwrap_or(&old.draft.brief);
                write::replace(&tx, &old.draft, brief, &Standing::Absent)?.ok_or_else(conflict)?
            }
            _ => return Err(conflict()),
        };

        // Like draft_agents, this is client metadata. Older clients can
        // still read and edit the draft and see the owner's original journal.
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS desktop_session(
                one INTEGER PRIMARY KEY CHECK(one=1),
                draft TEXT NOT NULL REFERENCES drafts(id), revision INTEGER NOT NULL,
                editor TEXT, request TEXT
            ) STRICT;",
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO desktop_session(one,draft,revision,editor,request) VALUES(1,?,?,?,NULL)",
            (
                &draft.id,
                draft.revision,
                (draft.brief.question() != text).then_some(text),
            ),
        )?;
        tx.commit()?;
        Ok(Some(Self {
            draft,
            text: text.into(),
            request: None,
        }))
    }

    /// Persist an identity before dispatch. A lost reply can never authorize
    /// another submission, even if this process dies during the exchange.
    pub fn reserve(&mut self, drafts: &Drafts, id: &str) -> Result<(), Error> {
        let mut db = drafts.history()?.ok_or_else(conflict)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::check(&tx, Some(self))?;

        if tx.execute(
            "UPDATE desktop_session SET request=?,editor=? WHERE one=1 AND request IS NULL",
            (id, &self.text),
        )? != 1
        {
            return Err(conflict());
        }

        tx.commit()?;
        self.request = Some(id.into());
        Ok(())
    }

    /// A concurrent edit can be the reason the owner refused admission.
    /// Release only our reservation, leaving the newer revision untouched.
    pub fn refused(&mut self, drafts: &Drafts) -> Result<(), Error> {
        let mut db = drafts.history()?.ok_or_else(conflict)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let id = self.request.as_deref().ok_or_else(conflict)?;

        // A different first request rules out this reservation. Preserve our
        // own admission and any reservation whose history cannot be verified.
        if planning::first_request(&tx, &self.draft.id)?.as_deref() == Some(id)
            || tx.execute(
                "UPDATE desktop_session SET request=NULL WHERE one=1 AND draft=? AND request=?",
                (&self.draft.id, id),
            )? != 1
        {
            return Err(conflict());
        }

        tx.commit()?;
        self.request = None;
        Ok(())
    }

    /// Another window may have observed the reservation before the sender
    /// received a refusal. A missing receipt alone never proves a refusal.
    pub fn release_confirmed(&self, drafts: &Drafts) -> Result<bool, Error> {
        let id = self.request.as_deref().ok_or_else(conflict)?;
        let mut db = drafts.history()?.ok_or_else(conflict)?;
        let tx = db.transaction()?;
        let saved = Self::read(&tx)?.ok_or_else(conflict)?;

        if saved.draft.id != self.draft.id
            || saved.draft.revision < self.draft.revision
            || saved.request == self.request
        {
            return Ok(false);
        }

        // Never follow a replacement request. Require a cleared bookmark
        // or a replacement verified in the same snapshot as the journal.
        let first = planning::first_request(&tx, &self.draft.id)?;
        Ok(first.as_deref() != Some(id) && (saved.request.is_none() || saved.request == first))
    }

    /// Only the last follow-up identity lives here. The proposal remains
    /// bookmarked and the review journal alone proves admission or settlement.
    pub fn follow_up(
        db: &Connection,
        draft: &str,
        proposal: &str,
    ) -> Result<Option<String>, Error> {
        let query = if tracks_follow_up(db)? {
            "SELECT follow_up FROM desktop_session WHERE one=1 AND draft=? AND request=?"
        } else {
            "SELECT NULL FROM desktop_session WHERE one=1 AND draft=? AND request=?"
        };

        db.query_row(query, [draft, proposal], |row| row.get(0))
            .optional()?
            .ok_or_else(conflict)
    }

    /// Called in the immediate transaction that checked the previous ID.
    /// A read (including opening a pre-GPUI.3 home) never upgrades storage.
    pub fn track(
        db: &Connection,
        draft: &str,
        proposal: &str,
        id: Option<&str>,
    ) -> Result<(), Error> {
        if !tracks_follow_up(db)? {
            db.execute_batch("ALTER TABLE desktop_session ADD COLUMN follow_up TEXT")?;
        }

        if db.execute(
            "UPDATE desktop_session SET follow_up=? WHERE one=1 AND draft=? AND request=?",
            (id, draft, proposal),
        )? != 1
        {
            return Err(conflict());
        }

        Ok(())
    }

    pub fn verify(&self, drafts: &Drafts) -> Result<(), Error> {
        if self.request.is_some() {
            return Err(conflict());
        }

        let mut db = drafts.history()?.ok_or_else(conflict)?;
        let tx = db.transaction()?;
        Self::check(&tx, Some(self))
    }

    fn check(db: &Connection, seen: Option<&Self>) -> Result<(), Error> {
        if Self::read(db)?.as_ref() != seen {
            return Err(conflict());
        }

        let Some(old) = seen else {
            return Ok(());
        };

        if let Some(id) = planning::first_request(db, &old.draft.id)? {
            return Err(Error::DraftAlreadyPlanned(id));
        }

        if old.draft.brief.context().is_some() || old.draft.brief.review_required() {
            return Err(Error::DraftScopeChanged);
        }

        Ok(())
    }

    fn read(db: &Connection) -> Result<Option<Self>, Error> {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='desktop_session')",
            [],
            |row| row.get(0),
        )?;

        if !exists {
            return Ok(None);
        }

        let row = db
            .query_row(
                "SELECT draft,revision,editor,request FROM desktop_session WHERE one=1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, revision, editor, request)) = row else {
            return Ok(None);
        };
        let draft = read(db, draft_id(&id).ok_or_else(conflict)?)?.ok_or_else(conflict)?;

        // A later CLI edit must never be described as the text of a
        // possibly delivered request. A verified receipt has its own brief.
        let text = match (editor, request.is_some(), draft.revision == revision) {
            (Some(text), true, _) | (Some(text), _, true) => text,
            (None, true, false) => String::new(),
            _ => draft.brief.question().to_owned(),
        };

        if request.is_none()
            && (draft.origin != Origin::Typed
                || draft.directory.is_some()
                || draft.directory_id.is_some()
                || (!text.trim().is_empty() && text.trim() != draft.brief.question()))
        {
            return Err(conflict());
        }

        Ok(Some(Self {
            draft,
            text,
            request,
        }))
    }
}

fn tracks_follow_up(db: &Connection) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('desktop_session') WHERE name='follow_up')",
        [],
        |row| row.get(0),
    )?)
}

fn conflict() -> Error {
    Error::DraftConflict
}
