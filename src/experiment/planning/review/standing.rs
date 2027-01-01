//! The approval a person sees is the only one their code may retire. The
//! preview captures it and the write that retires it derives it again.

use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{Error, Review, decision::Unavailable, invalid, planning, position};
use crate::experiment::planning::head::Head;

const CHANGED: &str = "Another client changed the approval.\n\
Nothing was saved or started. Reload before trying again";

/// One decision on one plan. Withdrawing and approving the same plan again
/// changes only the decision and the work that depends on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Receipt {
    proposal: String,
    revision: usize,
    plan_sha256: String,
    decision: String,
    decision_sha256: String,
    /// Evaluator preparations that end with this approval.
    preparations: Vec<String>,
}

impl std::fmt::Display for Receipt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "approval {} of plan v{} · plan SHA-256 {}",
            self.decision, self.revision, self.plan_sha256
        )?;

        if !self.preparations.is_empty() {
            write!(
                f,
                " · and its evaluator work {}",
                self.preparations.join(", ")
            )?;
        }

        Ok(())
    }
}

/// What a draft edit or a newer request would retire. An approval that could
/// not be verified is an error and never reads as [`Self::Absent`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::experiment) enum Standing {
    Absent,
    Approved(Receipt),
}

impl Standing {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Client edits must identify the approval they would supersede"
        )
    )]
    pub fn load(home: &Path, draft: &str) -> Result<Self, Error> {
        let mut db = planning::open(home)?;
        let db = db.transaction()?;
        Self::read(&db, draft)
    }

    pub fn read(db: &Connection, draft: &str) -> Result<Self, Error> {
        Self::derive(db, draft)
            .map_err(|e| invalid(&format!("cannot verify the approval of this draft ({e})")))
    }

    /// Call this in the immediate transaction that saves the edit or admits
    /// the request, before it writes anything.
    pub fn check(&self, db: &Connection, draft: &str) -> Result<(), Error> {
        if Self::read(db, draft)? != *self {
            return Err(invalid(CHANGED));
        }

        Ok(())
    }

    fn derive(db: &Connection, draft: &str) -> Result<Self, Error> {
        let Some(head) = Head::read(db, draft)? else {
            return Ok(Self::Absent);
        };
        let (record, sha256) = planning::find(db, &head.proposal)?;
        let position = position(db, &record)?;
        let Some(review) = Review::read(db, &record, &sha256, position)? else {
            return Ok(Self::Absent);
        };

        match review.receipt() {
            Ok((decision, link)) => Ok(Self::Approved(Receipt {
                proposal: review.id().into(),
                revision: review.number(),
                plan_sha256: review.latest().sha256.clone(),
                decision: decision.id.clone(),
                decision_sha256: link.sha256.clone(),
                preparations: review.dependents(&decision.id),
            })),
            // Unapproved work becomes historical too, like any proposal
            // after an edit, and needs no warning of its own.
            Err(
                Unavailable::Historical
                | Unavailable::Pending
                | Unavailable::Unapproved
                | Unavailable::Withdrawn,
            ) => Ok(Self::Absent),
            Err(reason) => Err(invalid(&reason.to_string())),
        }
    }
}
