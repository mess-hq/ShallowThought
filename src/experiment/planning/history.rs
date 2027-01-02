//! Read the original proposal and its separate review from a single
//! snapshot, independent of any service process or checkout.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::Connection;

use super::{
    Error,
    head::{Head, Position, position},
    invalid,
    journal::{exists, fetch, find, open},
    record::{Record, Stop},
    review,
};
use crate::experiment::service;

enum Detail {
    Planning,
    WithEvidenceSummaries,
}

/// A reader keeps working without the service, operator or checkout.
pub(in crate::experiment) struct History {
    pub review: Option<review::Review>,
    pub(super) has_reviews: Option<bool>,
    pub(super) record: Record,
    pub(super) sha256: String,
    pub(super) offline: bool,
    pub(super) position: Position,
}

impl History {
    #[cfg(test)]
    pub fn load(home: &Path, draft: &str, number: Option<i64>) -> Result<Option<Self>, Error> {
        let mut db = open(home)?;
        let db = db.transaction()?;
        Self::for_draft(&db, home, draft, number)
    }

    pub fn for_draft(
        db: &Connection,
        home: &Path,
        draft: &str,
        number: Option<i64>,
    ) -> Result<Option<Self>, Error> {
        if !exists(db)? {
            // Only the first draft format predates the proposal journal.
            // Later formats may still have independently held child calls.
            if db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? >= 2 {
                return Err(invalid("missing proposal journal"));
            }

            return Ok(None);
        }

        let Some((record, sha256)) = fetch(db, Some(draft), number)? else {
            // Say that a request was lost rather than that none was made.
            Head::read(db, draft)?;
            return Ok(None);
        };
        Self::read(db, home, record, sha256, Detail::WithEvidenceSummaries).map(Some)
    }

    pub fn by_id(home: &Path, id: &str) -> Result<Self, Error> {
        let mut db = open(home)?;
        let db = db.transaction()?;
        Self::for_proposal(&db, home, id)
    }

    pub fn for_proposal(db: &Connection, home: &Path, id: &str) -> Result<Self, Error> {
        let (record, sha256) = find(db, id)?;
        Self::read(db, home, record, sha256, Detail::WithEvidenceSummaries)
    }

    /// Question readers replay typed evidence in this same transaction.
    /// Skip the private history summaries and their separate replay.
    pub fn for_question(db: &Connection, home: &Path, id: &str) -> Result<Self, Error> {
        let (record, sha256) = find(db, id)?;
        Self::read(db, home, record, sha256, Detail::Planning)
    }

    pub fn draft(&self) -> &str {
        &self.record.inputs.draft_id
    }

    // A valid head says nothing about the survival of earlier proposals.
    // Check each other parent once, without replaying its reviews or using
    // its children to infer which proposal is current.
    pub fn missing_parent_calls(&self, db: &Connection, home: &Path) -> Vec<String> {
        let input = &self.record.inputs;

        // Without the review index, even intact older proposals cannot
        // open their own history. The current planning attempt has no plan.
        if self.has_reviews.is_none() {
            return review::Review::calls_without_plan(db, home, self.draft(), None);
        }

        if input.number == 1 && !matches!(self.position, Position::Unknown(_)) {
            return Vec::new();
        }

        let mut parents = BTreeSet::new();

        // The two journals were introduced separately. Loss of either
        // must not suppress receipts from the other.
        for query in [
            "SELECT DISTINCT proposal FROM rounds WHERE draft=? AND proposal<>?",
            "SELECT DISTINCT proposal FROM preparations WHERE draft=? AND proposal<>?",
        ] {
            if let Ok(mut statement) = db.prepare(query)
                && let Ok(rows) =
                    statement.query_map((&input.draft_id, &input.id), |r| r.get::<_, String>(0))
            {
                parents.extend(rows.flatten());
            }
        }

        parents
            .iter()
            .filter(|id| find(db, id).is_err())
            .flat_map(|id| review::Review::calls_without_plan(db, home, self.draft(), Some(id)))
            .collect()
    }

    fn read(
        db: &Connection,
        home: &Path,
        record: Record,
        sha256: String,
        detail: Detail,
    ) -> Result<Self, Error> {
        // The editable draft is separate from the verified request. Its
        // loss precludes current status, but cannot erase the frozen calls.
        let position = position(db, &record).unwrap_or_else(|_| {
            Position::Unknown("Cannot establish the latest request for this draft.".into())
        });
        let mut review = review::Review::read(db, &record, &sha256, position.clone())?;

        if let Some(review) = &mut review {
            if matches!(detail, Detail::WithEvidenceSummaries) {
                review.read_qualifications(db);
                review.read_experiments(db);
            }

            review.check_owner(home)?;
        }

        // An incomplete attempt and its accounting decision are verified
        // by the planning record alone. An unreadable review index cannot
        // establish that no earlier approval exists.
        let has_reviews = match review::has_history(db, &record.inputs.draft_id) {
            Ok(present) => Some(present),
            Err(_) if record.outstanding() => None,
            Err(error) => return Err(error),
        };

        let offline = record.held()
            && (service::owner_absent(home)? || service::owner_replaced(home, &record.owner));
        Ok(Self {
            has_reviews,
            record,
            review,
            sha256,
            offline,
            position,
        })
    }

    pub fn cancellable(&self) -> Option<&str> {
        if let Some(review) = &self.review {
            return review.cancellable();
        }

        (self.record.held() && !self.offline && self.record.stop.is_none())
            .then_some(&self.record.inputs.id)
    }

    /// Without an owner, show an open request as the next owner will
    /// record it. That read never changes the saved bytes.
    pub(super) fn stop(&self) -> Option<Stop> {
        if self.offline {
            Some(self.record.interrupted())
        } else {
            self.record.stop
        }
    }

    /// The request whose lost call a person may account for.
    pub fn unsettled(&self) -> Option<&str> {
        if let Some(review) = &self.review {
            return review.unsettled();
        }

        (self.stop() == Some(Stop::Uncertain)).then_some(&self.record.inputs.id)
    }
}
