//! Capabilities for one verified display. Never recreate a confirmation on
//! activation, even if the latest revision has identical plan bytes.

use std::{fmt, path::Path};

use rusqlite::Connection;

use super::super::{
    Error, Position, Stamp, calls,
    decision::{Action, Choice, Confirmation},
};
use super::{Review, Role, invalid, stale};
use crate::experiment::session::drafts::Cursor;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    stamp: Stamp,
    role: Role,
}

impl Target {
    pub(in crate::experiment) fn check(&self, review: &Review, role: Role) -> Result<(), Error> {
        if self.role != role || self.stamp != review.stamp() {
            return Err(stale());
        }

        Ok(())
    }
}

#[derive(Debug)]
pub struct Actions {
    /// Both calls must start from the same displayed tip.
    pub change: Option<Target>,
    /// Explain a missing correction alongside a still-available review or approval.
    pub change_limit: Option<&'static str>,
    pub retry: Option<Target>,
    pub decision: Option<Decision>,
    pub reason: &'static str,
}

impl Actions {
    pub(super) fn held(reason: &'static str) -> Self {
        Self {
            change: None,
            change_limit: None,
            retry: None,
            decision: None,
            reason,
        }
    }
}

pub struct Decision(Confirmation);

impl fmt::Debug for Decision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decision").finish_non_exhaustive()
    }
}

impl Decision {
    pub fn withdrawal(&self) -> Option<&str> {
        match &self.0.action {
            Action::Withdraw { approval, .. } => Some(approval),
            Action::Approve { .. } => None,
        }
    }

    pub(in crate::experiment) fn commit(
        self,
        home: &Path,
        proposal: &str,
    ) -> Result<String, Error> {
        if self.0.stamp.source.proposal != proposal {
            return Err(stale());
        }

        self.0.commit(home)
    }
}

impl Review {
    pub(super) fn actions(&self, additional_review: bool) -> Actions {
        if let Some(reason) = self.hold() {
            return Actions::held(reason);
        }

        let approved = self.receipt().is_ok();

        let choice = if approved {
            Choice::Withdraw
        } else {
            Choice::Approve
        };

        let decision = self
            .confirm(choice, additional_review)
            .ok()
            .map(|c| Decision(c.on_desktop()));

        // A skipped continuation can leave more history than the next call
        // can disclose. Even the shortest possible correction must fit.
        let change = self.target(Role::Change, "x");
        let retry = self.target(Role::Methodology, "");
        let change_limit = (!approved && change.is_none() && (retry.is_some() || decision.is_some()))
            .then_some("The saved discussion exceeds the disclosure limit for changes. Keep this history and request a fresh proposal to change the plan.");

        let reason = if approved {
            "Withdraw acceptance before requesting changes."
        } else if retry.is_some() {
            "A completed review is required before acceptance."
        } else if change.is_none() || self.assessment(self.number()).is_none() {
            "Saved material exceeds disclosure limits. Keep this history and request a fresh proposal."
        } else if decision.is_none() {
            "Address the critique in a correction. A new plan needs its own review."
        } else {
            "Acceptance is local. No experiment will start."
        };

        Actions {
            change,
            change_limit,
            retry,
            decision,
            reason,
        }
    }

    fn target(&self, role: Role, message: &str) -> Option<Target> {
        self.check_turn(role).ok()?;
        calls::bounded(self, role, message).ok()?;

        Some(Target {
            stamp: self.stamp(),
            role,
        })
    }

    fn hold(&self) -> Option<&'static str> {
        if self.problem.is_some() || matches!(self.position, Position::Unknown(_)) {
            return Some("Cannot verify the current record. Preserve the history and reload.");
        }

        if !self.current() {
            return Some("Historical proposal. Check the current draft in saved history.");
        }

        if self.unsettled().is_some() {
            return Some(
                "Check the process and possible charges before human accounting. Do not retry.",
            );
        }

        if self.pending().is_some()
            || self.awaiting_intent
            || self.rounds.open()
            || self.preparations.open()
        {
            return Some("Wait for the outstanding request to settle. You can close and reopen.");
        }

        None
    }

    /// Admission records a parentless intent. A conditional call or a result
    /// for a different ID cannot discharge this client's reservation.
    pub(in crate::experiment) fn received(&self, id: &str) -> bool {
        self.turns
            .iter()
            .any(|t| t.id() == id && t.intent.parent.is_none())
    }

    /// Also check the pre-admission interval under the decision or reservation
    /// write lock. No review event can invalidate a stale click in that gap.
    pub(in crate::experiment) fn check_desktop(&self, db: &Connection) -> Result<(), Error> {
        if let Some(reason) = self.hold() {
            return Err(invalid(reason));
        }

        if Cursor::follow_up(db, self.draft(), self.id())?.is_some_and(|id| !self.received(&id)) {
            return Err(stale());
        }

        Ok(())
    }

    pub(in crate::experiment) fn absent(&self, id: &str) -> bool {
        self.problem.is_none() && self.turns.iter().all(|t| t.id() != id)
    }
}
