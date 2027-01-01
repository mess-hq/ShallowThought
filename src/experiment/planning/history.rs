//! Read the original proposal and its separate review from a single
//! snapshot, independent of any service process or checkout.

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

/// A reader keeps working without the service, operator or checkout.
pub(in crate::experiment) struct History {
    pub review: Option<review::Review>,
    pub(super) has_reviews: bool,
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
        Self::read(db, home, record, sha256).map(Some)
    }

    pub fn by_id(home: &Path, id: &str) -> Result<Self, Error> {
        let mut db = open(home)?;
        let db = db.transaction()?;
        Self::for_proposal(&db, home, id)
    }

    pub fn for_proposal(db: &Connection, home: &Path, id: &str) -> Result<Self, Error> {
        let (record, sha256) = find(db, id)?;
        Self::read(db, home, record, sha256)
    }

    pub fn draft(&self) -> &str {
        &self.record.inputs.draft_id
    }

    // A missing latest proposal can leave a readable older one. Its
    // summary will not contain the lost proposal's outstanding calls.
    pub fn calls_may_be_missing(&self) -> bool {
        matches!(self.position, Position::Unknown(_))
            && self.unsettled().is_none()
            && self.cancellable().is_none()
    }

    fn read(db: &Connection, home: &Path, record: Record, sha256: String) -> Result<Self, Error> {
        let position = position(db, &record)?;
        let mut review = review::Review::read(db, &record, &sha256, position.clone())?;

        if let Some(review) = &mut review {
            review.read_qualifications(db);
            review.read_experiments(db);
            review.check_owner(home)?;
        }

        let offline = record.held() && service::owner_absent(home)?;
        Ok(Self {
            has_reviews: review::has_history(db, &record.inputs.draft_id)?,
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
