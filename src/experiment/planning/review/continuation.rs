//! A conditional review belongs to the live operation that produced the
//! candidate. Replay reconstructs its authority to verify an intent, but
//! only the original owner has the in-memory continuation to dispatch it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    super::{Grant, Settings, contract::Answer},
    Error, Intent, Job, Record, Role, Turn,
    calls::{Inputs, bounded, reviewer_stdin},
    journal::{self, Entry},
    slot_free, stale,
};
use crate::experiment::{definition::agents, store, worker::Launch};

/// Valid only at the journal boundary immediately after a new plan.
pub(super) struct Permit {
    parent: String,
    candidate: String,
    grant: Grant,
    settings: Settings,
    owner: String,
    build: String,
    settled_ms: u64,
    deadline_ms: u64,
}

impl Permit {
    pub fn proposal(record: &Record, sha256: &str) -> Option<Self> {
        if !matches!(record.version, 2 | 3) {
            return None;
        }

        let i = &record.inputs;
        Some(Self {
            parent: i.id.clone(),
            candidate: sha256.into(),
            grant: record.grant.clone(),
            settings: i.settings().review_only()?,
            owner: record.owner.clone(),
            build: record.build.clone(),
            settled_ms: record.attempts.last()?.completion.as_ref()?.settled_ms,
            deadline_ms: record.deadline_ms,
        })
    }

    pub fn correction(turn: &Turn) -> Option<Self> {
        let intent = &turn.intent;

        if intent.inputs.role != Role::Change || intent.grant.name != Role::Change.grant() {
            return None;
        }

        let done = turn.completion.as_ref()?;
        Some(Self {
            parent: turn.id().into(),
            candidate: done.revision_sha256.clone()?,
            grant: intent.grant.clone(),
            settings: intent.inputs.settings.review_only()?,
            owner: intent.owner.clone(),
            build: intent.build.clone(),
            settled_ms: done.result.settled_ms,
            deadline_ms: intent.deadline_ms,
        })
    }

    pub fn allows(&self, intent: &Intent, parent: &str) -> bool {
        intent.inputs.role == Role::Methodology
            && self.parent == parent
            && self.grant == intent.grant
            && self.settings == intent.inputs.settings
            && self.owner == intent.owner
            && self.build == intent.build
            && self.deadline_ms == intent.deadline_ms
            && (self.settled_ms..self.deadline_ms).contains(&intent.accepted_ms)
    }

    pub fn awaiting_intent(&self, home: &Path) -> bool {
        // The owner checks the deadline before committing its decision.
        // A reader past that deadline can still be waiting for the commit.
        !crate::experiment::service::owner_departed(home, &self.owner)
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    Cancelled,
    Deadline,
    Settings,
    Disclosure,
}

impl Reason {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled before the reviewer started",
            Self::Deadline => "the operation ran out of time before review",
            Self::Settings => "the previewed operator settings are no longer available",
            Self::Disclosure => "the frozen inputs exceed current disclosure limits",
        }
    }
}

pub(in crate::experiment::planning) struct Continuation {
    home: PathBuf,
    proposal: String,
    parent: String,
    candidate: String,
}

impl Continuation {
    pub fn proposal(home: &Path, record: &Record, sha256: &str) -> Option<Self> {
        if !matches!(record.version, 2 | 3) || !matches!(record.answer(), Some(Answer::Proposal(_)))
        {
            return None;
        }

        let id = &record.inputs.id;
        Some(Self::new(home, id, id, sha256))
    }

    pub(super) fn new(home: &Path, proposal: &str, parent: &str, candidate: &str) -> Self {
        Self {
            home: home.into(),
            proposal: proposal.into(),
            parent: parent.into(),
            candidate: candidate.into(),
        }
    }

    /// Commit a distinct intent before spawn. A crash before this commit
    /// leaves a readable plan with no outstanding reviewer to account for.
    pub fn admit(
        &self,
        launch: &Launch,
        path: &OsStr,
        cancelled: bool,
        expired: bool,
    ) -> Result<Option<Job>, Error> {
        journal::append(&self.home, &self.proposal, |review, db| {
            review.check_turn(Role::Methodology)?;
            let permit = review
                .permit
                .as_ref()
                .filter(|p| p.parent == self.parent && p.candidate == self.candidate)
                .ok_or_else(stale)?;

            slot_free(db)?;

            if cancelled {
                return Ok((Entry::Skipped(Reason::Cancelled), None));
            }

            if expired || store::now_ms()? >= permit.deadline_ms {
                return Ok((Entry::Skipped(Reason::Deadline), None));
            }

            let current = agents::DraftSettings::load(&self.home, db, review.draft())
                .and_then(|p| Settings::single(&p, agents::Role::Reviewer, launch, path))
                .and_then(|s| s.limited(permit.settings.seconds));

            if current.as_ref().ok() != Some(&permit.settings) {
                return Ok((Entry::Skipped(Reason::Settings), None));
            }

            let Ok(request) = bounded(review, Role::Methodology, "") else {
                return Ok((Entry::Skipped(Reason::Disclosure), None));
            };
            let inputs = Inputs::new(db, &request, "", permit.settings.clone())?;
            let accepted_ms = store::now_ms()?;

            if !(permit.settled_ms..permit.deadline_ms).contains(&accepted_ms) {
                return Ok((Entry::Skipped(Reason::Deadline), None));
            }

            let intent = Intent {
                inputs,
                grant: permit.grant.clone(),
                owner: permit.owner.clone(),
                build: permit.build.clone(),
                accepted_ms,
                deadline_ms: permit.deadline_ms,
                parent: Some(self.parent.clone()),
                reviewer_stdin: reviewer_stdin(&request)?,
            };
            let next = Job::new(&self.home, review, &intent, request);
            #[cfg(test)]
            crate::experiment::tests::checkpoint("methodology-before-commit");
            Ok((Entry::Intent(Box::new(intent)), Some(next)))
        })
    }
}
