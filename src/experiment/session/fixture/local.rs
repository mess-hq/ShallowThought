//! The same canonical brief, private revisions and reusable TOML copies
//! as the original sessions. Keep the value under review across races.

use std::path::Path;

use serde::Deserialize;

use super::super::library::{Library, Shelf};
use super::{Brief, Client, Draft, Error, Local, Origin, grants::Offer, invalid};
use crate::experiment::{definition, planning::review::Standing};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Edit {
    Question(String),
    Add(String),
    Context(Option<String>),
    ToggleReview,
}

pub(super) struct Change {
    draft: Draft,
    brief: Brief,
    standing: Standing,
}

impl Change {
    pub(super) fn describe(&self) -> String {
        match &self.standing {
            Standing::Approved(receipt) => receipt.to_string(),
            Standing::Absent => String::new(),
        }
    }

    pub(super) fn save(self, client: &mut Client) -> Result<String, Error> {
        let draft = client
            .drafts
            .save(&self.draft, &self.brief, &self.standing, &client.local())?
            .ok_or_else(|| invalid("draft revision changed"))?;
        client.load(&draft.id)
    }
}

impl Client {
    fn local(&self) -> Local<'_> {
        Local {
            directory: Some(&self.directory),
            greeting: "",
        }
    }

    pub(super) fn create(&mut self, question: &str, review: bool) -> Result<String, Error> {
        let brief = Brief::new(question, None, review)?;
        let draft = self.drafts.create(&brief, &Origin::Typed, &self.local())?;
        self.load(&draft.id)
    }

    pub(super) fn import(&mut self, path: &Path, review: bool) -> Result<String, Error> {
        let path = self.directory.join(path);
        let (brief, sha256, selected) = Brief::open(&path)?;
        let brief = brief.reviewed(review || brief.review_required());
        let origin = Origin::File {
            path: path.to_str().map(str::to_owned),
            sha256,
        };

        let draft = match selected {
            Some(s) => self
                .drafts
                .create_with(&brief, &origin, &self.local(), Some(&s))?,
            None => self.drafts.create(&brief, &origin, &self.local())?,
        };

        self.load(&draft.id)
    }

    pub(super) fn edit(&mut self, change: Edit) -> Result<String, Error> {
        let draft = self.draft().clone();
        let old = &draft.brief;

        let brief = match change {
            Edit::Question(text) => old.asking(&text)?,
            Edit::Add(text) => old.adding(&text)?,
            Edit::Context(text) => old.within(text.as_deref())?,
            Edit::ToggleReview => old.reviewed(!old.review_required()),
        };

        let standing = Standing::load(&self.home, &draft.id)?;
        self.offer(Offer::Edit(Box::new(Change {
            draft,
            brief,
            standing,
        })))
    }

    pub(super) fn copy(&mut self, name: String, project: bool) -> Result<String, Error> {
        let root = definition::nearest(&self.directory).map(|(_, path)| path);
        let library = Library {
            project: root.or_else(|| Some(self.directory.clone())),
            home: self.home.clone(),
        };

        let shelf = if project {
            Shelf::Project
        } else {
            Shelf::Personal
        };

        let preview = library.preview(self.draft(), shelf, name)?;
        self.offer(Offer::Copy(Box::new(preview)))
    }
}
