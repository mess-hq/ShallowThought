//! A single desktop bookmark alongside the existing drafts. An unrelated
//! CLI draft must never become the editor's autosave destination.

use super::{
    Brief, Connection, Draft, Drafts, Error, OptionalExtension, Origin, Standing,
    TransactionBehavior, draft_id, invalid, planning, prepare, read, write,
};

// Cold reads of a submitted request need no editable draft. The verified
// planning record supplies its own brief, even if the draft was lost.
#[derive(PartialEq, Eq)]
enum Anchor {
    Editor(Box<Draft>),
    Submitted { id: String, revision: i64 },
}

#[derive(PartialEq, Eq)]
pub(in crate::experiment) struct Cursor {
    anchor: Anchor,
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

    pub fn draft_id(&self) -> &str {
        match &self.anchor {
            Anchor::Editor(draft) => &draft.id,
            Anchor::Submitted { id, .. } => id,
        }
    }

    pub fn draft(&self) -> Result<&Draft, Error> {
        match &self.anchor {
            Anchor::Editor(draft) => Ok(draft),
            Anchor::Submitted { .. } => Err(conflict()),
        }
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
                let draft = old.draft()?;
                let brief = brief.as_ref().unwrap_or(&draft.brief);
                write::replace(&tx, draft, brief, &Standing::Absent)?.ok_or_else(conflict)?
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
            anchor: Anchor::Editor(Box::new(draft)),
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
        let original = self.draft()?;

        // A different first request rules out this reservation. Preserve our
        // own admission and any reservation whose history cannot be verified.
        if planning::first_request(&tx, &original.id)?.as_deref() == Some(id)
            || tx.execute(
                "UPDATE desktop_session SET request=NULL WHERE one=1 AND draft=? AND request=?",
                (&original.id, id),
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

        if saved.draft_id() != self.draft_id()
            || saved.revision() < self.revision()
            || saved.request == self.request
        {
            return Ok(false);
        }

        // Never follow a replacement request. Require a cleared bookmark
        // or a replacement verified in the same snapshot as the journal.
        let first = planning::first_request(&tx, self.draft_id())?;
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

    fn revision(&self) -> i64 {
        match &self.anchor {
            Anchor::Editor(draft) => draft.revision,
            Anchor::Submitted { revision, .. } => *revision,
        }
    }

    fn check(db: &Connection, seen: Option<&Self>) -> Result<(), Error> {
        if Self::read(db)?.as_ref() != seen {
            return Err(conflict());
        }

        let Some(old) = seen else {
            return Ok(());
        };

        let draft = old.draft()?;

        if let Some(id) = planning::first_request(db, &draft.id)? {
            return Err(Error::DraftAlreadyPlanned(id));
        }

        if draft.brief.context().is_some() || draft.brief.review_required() {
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
        let key = draft_id(&id).ok_or_else(conflict)?;

        if let Some(proposal) = &request
            && (!proposal.starts_with("proposal-") || !planning::request_id(proposal))
        {
            return Err(conflict());
        }

        if request.is_some() {
            return Ok(Some(Self {
                anchor: Anchor::Submitted { id, revision },
                text: editor.unwrap_or_default(),
                request,
            }));
        }

        let draft = read(db, key)?.ok_or_else(conflict)?;
        let text = editor
            .filter(|_| draft.revision == revision)
            .unwrap_or_else(|| draft.brief.question().to_owned());

        if draft.origin != Origin::Typed
            || draft.directory.is_some()
            || draft.directory_id.is_some()
            || (!text.trim().is_empty() && text.trim() != draft.brief.question())
        {
            return Err(conflict());
        }

        Ok(Some(Self {
            anchor: Anchor::Editor(Box::new(draft)),
            text,
            request: None,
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
