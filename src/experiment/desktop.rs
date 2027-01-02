//! One standalone question and local design decision. The desktop client
//! serializes these operations off its render thread. No execution grants.

mod follow_up;
mod request;
mod settings;

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use super::{
    Error,
    definition::agents::Setup,
    planning::{History, Preview, Task, review},
    service,
    session::{Drafts, drafts::Cursor},
};

pub use super::planning::desktop::{Agent, Disclosure, Phase, Reading, Section, Selection};
pub use follow_up::ReviewSendError;
pub use request::{Recipients, Request, SetupNeed};
pub use review::desktop::{
    Actions, Assessment, Concern, Decision, DecisionReceipt, FollowUp, Plan, ReceiptAction,
    ReviewDisclosure, RevisionChange, Target, Verdict,
};
pub use settings::{
    AgentSettings, Change, Cli, Defaults, Difference, Edit, Field, InstallationEdit, Problem,
    Program, Provider, SaveError, VersionRead,
};

/// The only copy of the currently offered grant inputs. A disclosure can
/// identify this offer, but contains neither credentials nor launch paths.
pub struct Desktop {
    home: PathBuf,
    drafts: Drafts,
    cursor: Option<Cursor>,
    offer: Option<Preview>,
    follow_up: Option<review::Preview>,
    // A display hint if even the journal is unreadable. Only the bookmark
    // and journal in a single snapshot can authorize any further action.
    last_review: Option<String>,
    unsaved: bool,
}

impl fmt::Debug for Desktop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Desktop").finish_non_exhaustive()
    }
}

impl Desktop {
    pub fn open() -> Result<Self, Error> {
        Self::at(service::home_path()?)
    }

    pub fn text(&self) -> &str {
        self.cursor.as_ref().map_or("", |c| &c.text)
    }

    /// Even a failed write withdraws the previous offer.
    pub fn edit(&mut self, text: &str) -> Result<(), Error> {
        self.withdraw();
        self.unsaved = true;
        self.cursor = Cursor::save(&self.drafts, self.cursor.as_ref(), text)?;
        self.unsaved = false;
        Ok(())
    }

    /// Withdraw even an unchanged request when the settings window opens.
    pub fn withdraw(&mut self) {
        self.offer = None;
        self.follow_up = None;
    }

    fn verify(&mut self) -> Result<(), Error> {
        self.withdraw();

        if self.unsaved {
            return Err(stale());
        }

        if let Some(cursor) = &self.cursor {
            cursor.verify(&self.drafts)?;
        }

        Ok(())
    }

    /// Produce both the short disclosure and the full local inspection.
    /// Nothing starts a service, executes an agent or opens a checkout.
    pub fn preview(&mut self) -> Result<Option<Disclosure>, Error> {
        self.verify()?;

        if Setup::absent(&self.home)? {
            return Err(Error::EnvironmentRequired);
        }

        if self.text().trim().is_empty() {
            return Ok(None);
        }

        self.prepare().map(Some)
    }

    fn prepare(&mut self) -> Result<Disclosure, Error> {
        let cursor = self.cursor.as_ref().ok_or_else(stale)?;
        let preview = Preview::prepare(cursor.draft()?, &self.home, false)?;
        let display = preview.disclosure()?;
        self.offer = Some(preview);
        Ok(display)
    }

    /// Consume only the offer that was on screen for the activation.
    /// The owner independently checks revision, settings, grant and slot
    /// in the admission transaction. Always call `reading` after this,
    /// including on error: a response may be lost after durable admission.
    pub fn start(&mut self, id: &str, cancel: &AtomicBool) -> Result<(), Error> {
        let offer = self.offer.take().ok_or_else(stale)?;
        let cursor = self.cursor.as_mut().ok_or_else(stale)?;
        cursor.verify(&self.drafts)?;
        let fresh = Preview::prepare(cursor.draft()?, &self.home, false)?;

        if !offer.still_current(id, fresh)? {
            return Err(stale());
        }

        let job = Task::Propose(Box::new(offer.grant()?));
        cursor.reserve(&self.drafts, id)?;
        let result = service::plan(job, cancel);

        if let Err(error) = &result
            && !matches!(error, Error::PlanningReceiptUnconfirmed(_))
        {
            // A service error can also occur after journal admission, for
            // example if the owner cannot create its worker thread.
            cursor.refused(&self.drafts)?;
        }

        result
    }

    /// Observe this exact identity from the private journal. An absent or
    /// unverifiable receipt is a stop, never an invitation to send again.
    pub fn reading(&self) -> Option<Reading> {
        self.revision(Selection::Latest)
    }

    pub fn revision(&self, selection: Selection) -> Option<Reading> {
        let cursor = self.cursor.as_ref()?;
        let id = cursor.request.as_deref()?;

        Some(match self.snapshot(selection) {
            Ok(reading) => reading,
            Err(_) if matches!(cursor.release_confirmed(&self.drafts), Ok(true)) => {
                Reading::refused(id, &cursor.text)
            }
            Err(_) => Reading::unconfirmed(id, &cursor.text, self.last_review.as_deref()),
        })
    }

    fn snapshot(&self, selection: Selection) -> Result<Reading, Error> {
        let mut db = self.drafts.inspection()?.ok_or_else(stale)?;
        let tx = db.transaction()?;
        let history = self.history(&tx)?;
        let id = self.proposal()?;
        let follow_up = Cursor::follow_up(&tx, history.draft(), id)?;
        history.reading_at(selection, follow_up.as_deref())
    }

    fn at(home: PathBuf) -> Result<Self, Error> {
        let drafts = Drafts::new(home.clone());
        let cursor = Cursor::load(&drafts)?;
        Ok(Self {
            home,
            drafts,
            cursor,
            offer: None,
            follow_up: None,
            last_review: None,
            unsaved: false,
        })
    }
}

/// The same executable must answer the owner's identity handshake. Enter
/// the ordinary service directly, before starting any window or UI runtime.
pub fn serve() -> Result<(), Error> {
    let stop = Arc::new(AtomicBool::new(false));

    for signal in [SIGINT, SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }

    let build = format!(
        "Shallow Thought desktop {} {}",
        env!("CARGO_PKG_VERSION"),
        env!("THO_BUILD_COMMIT")
    );
    service::serve(&build, &stop)
}

fn stale() -> Error {
    Error::Invalid("The request changed. Check the updated details before starting again.".into())
}

#[cfg(test)]
mod tests;
