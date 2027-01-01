//! Typed operations for the offline Python assertions. Runs only in the
//! library test worker. Two workers can retain different revisions or
//! previews while a real service process owns the shared journal.

mod grants;
mod local;
mod settings;
#[cfg(test)]
mod tests;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::json;

use super::{Brief, Draft, Drafts, Error, Origin, drafts::Local, history, invalid};
use crate::experiment::{
    escape::displayed,
    planning::{
        History,
        review::{Review, Role, perspectives::Roster},
    },
    service,
};
use grants::Offer;
use local::Edit;
use settings::{Preferences, SetupChange};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Operation {
    Create { question: String, review: bool },
    Import { file: PathBuf, review: bool },
    Load { id: String },
    LoadDraft { id: String },
    Edit { change: Edit },
    Copy { name: String, project: bool },
    Preferences { changes: Preferences },
    Setup { changes: Vec<SetupChange> },
    Inventory,
    Propose { inventory: bool },
    Discuss { role: Role, message: String },
    Decide { withdraw: bool, review: bool },
    Pools,
    Roster,
    Perspectives { question: String, agents: String },
    Prepare { correction: Option<String> },
    Checks { redesign: bool },
    Validate { recipient: Option<String> },
    Assign,
    Qualification,
    InspectTested,
    Experiment,
    Reviewers,
    Inspect { handle: u64 },
    Commit { handle: u64 },
    Discard,
    Outstanding { lost: bool },
    Cancel { request: String },
    Account { request: String },
}

struct Client {
    home: PathBuf,
    drafts: Drafts,
    directory: PathBuf,
    draft: Option<Draft>,
    review: Option<Review>,
    roster: Option<Roster>,
    offer: Option<Offer>,
    handle: u64,
}

impl Client {
    fn new() -> Self {
        Self::at(
            service::home_path().unwrap(),
            std::env::current_dir().unwrap(),
        )
    }

    fn at(home: PathBuf, directory: PathBuf) -> Self {
        Self {
            drafts: Drafts::new(home.clone()),
            home,
            directory,
            draft: None,
            review: None,
            roster: None,
            offer: None,
            handle: 0,
        }
    }

    fn draft(&self) -> &Draft {
        self.draft.as_ref().unwrap()
    }

    fn review(&self) -> &Review {
        self.review.as_ref().unwrap()
    }

    fn load(&mut self, id: &str) -> Result<String, Error> {
        let (draft, history) = if id.starts_with("proposal-") {
            let history = History::by_id(&self.home, id)?;
            (self.drafts.load(history.draft())?, Some(history))
        } else {
            (self.drafts.load(id)?, History::load(&self.home, id, None)?)
        };
        let mut text = history::describe(&draft);

        if let Some(record) = &history {
            text.push('\n');
            text.push_str(&record.summary(&draft));
        }

        self.review = history.and_then(|h| h.review);
        self.draft = Some(draft);

        if let Some(review) = &self.review {
            text.push('\n');
            text.push_str(&review.open_plan());
        }

        Ok(text)
    }

    fn refresh(&mut self) -> Result<(), Error> {
        let id = self.review().id();
        self.review = Some(Review::load(&self.home, id)?);
        Ok(())
    }

    fn apply(&mut self, operation: Operation) -> Result<String, Error> {
        use Operation::*;

        // The handle identifies an in-memory Rust value, not a code, a
        // saved grant or a way to reconstruct a preview from its inputs.
        let pending = self.offer.take();
        self.handle += 1;

        match operation {
            Inspect { handle } | Commit { handle } => {
                let offer = pending
                    .filter(|_| handle == self.handle - 1)
                    .ok_or_else(|| invalid("stale or consumed preview"))?;

                if matches!(operation, Inspect { .. }) {
                    let details = offer.inspect()?;
                    let summary = self.offer(offer)?;
                    return Ok(format!("{details}\n{summary}"));
                }

                offer.commit(self)
            }
            Discard => Ok(String::new()),
            Create { question, review } => self.create(&question, review),
            Import { file, review } => self.import(&file, review),
            Load { id } => self.load(&id),
            LoadDraft { id } => {
                let draft = self.drafts.load(&id)?;
                let text = history::describe(&draft);
                self.draft = Some(draft);
                self.review = None;
                Ok(text)
            }
            Edit { change } => self.edit(change),
            Copy { name, project } => self.copy(name, project),
            Preferences { changes } => self.preferences(changes),
            Setup { changes } => self.setup(changes),
            Inventory => self.inventory(),
            Propose { inventory } => self.propose(inventory),
            Discuss { role, message } => self.discuss(role, &message),
            Decide { withdraw, review } => self.decide(withdraw, review),
            Pools => self.pools(),
            Roster => self.roster(),
            Perspectives { question, agents } => self.perspectives(&question, &agents),
            Prepare { correction } => self.prepare(correction.as_deref()),
            Checks { redesign } => self.checks(redesign),
            Validate { recipient } => self.validate(recipient.as_deref()),
            Assign => self.assign(),
            Qualification => self.qualification(),
            InspectTested | Experiment => self.experiment(matches!(operation, InspectTested)),
            Reviewers => match pending {
                Some(Offer::Prepare(preview)) => Ok(json!(preview.reviewers()).to_string()),
                _ => Err(invalid("missing review preview")),
            },
            Outstanding { lost } => {
                let history = History::load(&self.home, &self.draft().id, None)?.unwrap();

                let id = if lost {
                    history.unsettled()
                } else {
                    history.cancellable()
                };

                Ok(id.unwrap_or_default().to_owned())
            }
            Cancel { request } => {
                service::cancel_planning(&request)?;
                Ok(request)
            }
            Account { request } => {
                service::settle_planning(&request)?;
                Ok(request)
            }
        }
    }

    fn respond(&mut self, operation: Operation) -> String {
        let result = self.apply(operation);
        let (text, error) = match result {
            Ok(text) => (text, None),
            Err(error) => (String::new(), Some(displayed(&error.to_string()))),
        };

        json!({
            "text": text,
            "error": error,
            "handle": self.offer.as_ref().map(|_| self.handle),
            "draft": self.draft.as_ref().map(|d| &d.id),
            "proposal": self.review.as_ref().map(Review::id),
        })
        .to_string()
    }
}

pub(in crate::experiment) fn drive() {
    let mut client = Client::new();

    for line in io::stdin().lock().lines() {
        let operation = serde_json::from_str(&line.unwrap()).unwrap();
        let reply = client.respond(operation);
        let mut out = io::stdout().lock();

        if writeln!(out, "\n{reply}")
            .and_then(|()| out.flush())
            .is_err()
        {
            break;
        }
    }
}
