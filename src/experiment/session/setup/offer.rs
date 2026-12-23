//! Offer setup where a proposal would otherwise have nobody to ask. The
//! question is already saved, and declining changes nothing.

use std::io::Write;

use super::{CANCELLED, CARET, Finish, Pinned, Runs, Session, Source, Step};
use crate::experiment::{
    definition::agents::{DraftSettings, Stored},
    session::Draft,
};

/// What a request may do next.
pub(in crate::experiment::session) enum Offered {
    Continue,
    /// Something else changed meanwhile. Show the current choices first.
    Recheck,
    Back,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(in crate::experiment::session) fn offer_setup(&mut self, draft: &Draft) -> Step<Offered> {
        let Some(db) = self.drafts.history()? else {
            return Ok(Offered::Continue);
        };
        let home = &self.library.home;

        let Some(reason) = DraftSettings::unequipped(home, &db, &draft.id, &self.path) else {
            return Ok(Offered::Continue);
        };
        let before = Stored::read(&db, &draft.id)?;
        let prompt = format!(
            "{reason} Your question is saved.\n[1] Set up an agent   [Enter] Back to draft"
        );

        if self.ask(&prompt, CARET)?.trim() != "1" {
            return Ok(Offered::Back);
        }

        let pinned = before
            .selection
            .as_ref()
            .map_or_else(Pinned::new, |saved| saved.agents.clone());

        let refused = match self.configure(&pinned)? {
            Finish::Settled(text) => {
                self.show(&format!("{text}\n\n"))?;
                false
            }
            Finish::Refused(reason) => {
                self.show(&format!("{reason}\n\n"))?;
                true
            }
            Finish::Cancelled => {
                self.show(&format!("{CANCELLED}\n"))?;
                return Ok(Offered::Back);
            }
        };

        // A preview trusts the draft it is given. This one was read before
        // the questions above, so another terminal may have changed it. The
        // draft menu then offers the newer version.
        if self.drafts.load(&draft.id).ok().as_ref() != Some(draft) {
            return Ok(Offered::Back);
        }

        if refused || Stored::read(&db, &draft.id)? != before {
            return Ok(Offered::Recheck);
        }

        Ok(Offered::Continue)
    }
}
