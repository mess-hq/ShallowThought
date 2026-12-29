//! Applicability is a local decision about a counted submission. It neither
//! depends on a runner nor reserves work. Keep the verified preparation as
//! the source of the author request, complete reply and attempt.

mod eligibility;
mod storage;

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;

use super::{Basis, Error, Record, Review, hash, invalid, planning, record::Digests};
use crate::experiment::{
    planning::{Grant, digest, review::journal as events},
    reviewed_controls::{
        Identity,
        catalog::{Catalog as Snapshot, Checks, Entry},
    },
};

pub(super) use eligibility::{Assessment, Obstacle, PublicMatch};
pub(super) use storage::Assignments;

const POLICY_V1: u32 = 1;
const CURRENT_POLICY: u32 = POLICY_V1;
const CHANGED: &str = "The assignment target changed. Reload and inspect evaluator checks";
const MISSING: &str = "Reviewed catalog v1 missing or unusable. Install the reviewed checks-v1.json in the private home and retry assign checks";

/// This is also the historical identity. A revision digest includes its
/// ancestry. The interface separately names the exact plan content.
#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Target<'a> {
    basis: &'a Basis,
    constraints: &'a str,
    permissions: &'a str,
    preparation: &'a str,
    number: i64,
    preparation_sha256: String,
    author_grant: &'a Grant,
    request_sha256: &'a str,
    schema_sha256: &'a str,
    pub interface: &'a Identity,
    pub draft: &'a Digests,
}

impl<'a> Target<'a> {
    /// The preparation reader has already reconstructed the original request,
    /// approval event and submission digest, including the entire attempt.
    fn recorded(review: &'a Review, record: &'a Record) -> Result<Self, Obstacle> {
        if record.held() {
            return Err(Obstacle::Unsettled);
        }

        if record.inputs.generated.is_some() {
            return Err(Obstacle::Generated);
        }

        let draft = record
            .draft
            .as_ref()
            .filter(|_| record.counted())
            .ok_or(Obstacle::NoDraft)?;
        let inputs = &record.inputs;
        let interface = inputs
            .binding
            .as_ref()
            .filter(|_| record.version == 2)
            .ok_or(Obstacle::Generic)?;

        // A checked provider can begin before it is allowed to receive
        // the request. A counted reply must also have a timely handoff.
        let attempt = record.attempt.as_ref().ok_or(Obstacle::NoDraft)?;
        let settled = attempt
            .completion
            .as_ref()
            .ok_or(Obstacle::NoDraft)?
            .settled_ms;

        if !attempt.sent_ms.is_some_and(|sent| {
            (attempt.started_ms..=settled).contains(&sent) && sent < record.deadline_ms
        }) {
            return Err(Obstacle::Delivery);
        }

        let revision = review
            .revision(record.basis.revision)
            .ok_or(Obstacle::Damaged)?;
        let plan = &revision.plan;

        if hash(plan).map_err(|_| Obstacle::Damaged)? != interface.plan_content_sha256 {
            return Err(Obstacle::Changed);
        }

        Ok(Self {
            basis: &record.basis,
            constraints: &plan.constraints,
            permissions: &plan.permissions,
            preparation: &inputs.id,
            number: inputs.number,
            preparation_sha256: hash(record).map_err(|_| Obstacle::Damaged)?,
            author_grant: &record.grant,
            request_sha256: &inputs.stdin_sha256,
            schema_sha256: &inputs.schema_sha256,
            interface,
            draft,
        })
    }

    fn decision(&self, catalog: &Snapshot) -> Option<Decision> {
        let entry = catalog.select(self.interface)?;
        let body = serde_json::to_vec(&Binding {
            policy: POLICY_V1,
            target: self,
            checks: &entry.checks,
        })
        .ok()?;
        let id = format!("assignment-{}", digest(&body));
        Some(Decision { id, body })
    }
}

#[derive(Serialize)]
struct Binding<'a> {
    policy: u32,
    target: &'a Target<'a>,
    checks: &'a Checks,
}

struct Decision {
    id: String,
    body: Vec<u8>,
}

/// Only a byte-for-byte rederivation from the private journal can yield this.
pub(super) struct Verified {
    pub id: String,
    pub entry: std::sync::Arc<Entry>,
    pub policy: u32,
}

impl Review {
    pub fn assignable_draft(&self) -> Option<usize> {
        let view = self.applicability(None);
        matches!(view.assigned(), Err(Obstacle::Unassigned)).then_some(self.preparations.list.len())
    }

    pub fn assign_checks(&self, home: &Path) -> Result<usize, Error> {
        let request = self.assignment_request(home)?;
        let mut db = planning::open(home)?;
        request.commit(&mut db)?;
        Ok(self.preparations.list.len())
    }

    /// Capture what was on screen, before reading anything external. Even
    /// if the file disappears, a concurrent commit may already suffice.
    pub(super) fn assignment_request(&self, home: &Path) -> Result<Request<'_>, Error> {
        let target = self
            .applicability(None)
            .target
            .map_err(|why| invalid(&why.to_string()))?;
        let prior = self.preparations.assignments.get(target.number);

        let snapshot = if prior.is_none() {
            Snapshot::read(home)
        } else {
            None
        };

        Ok(Request {
            intended: prior
                .map(|p| p.id.to_owned())
                .or_else(|| target.decision(snapshot.as_ref()?).map(|d| d.id)),
            target,
            snapshot,
        })
    }
}

pub(super) struct Request<'a> {
    target: Target<'a>,
    intended: Option<String>,
    snapshot: Option<Snapshot>,
}

impl Request<'_> {
    pub(super) fn commit(self, db: &mut Connection) -> Result<(), Error> {
        let behavior = if self.snapshot.is_some() {
            TransactionBehavior::Immediate
        } else {
            // A known assignment or missing file can only replay a decision.
            TransactionBehavior::Deferred
        };

        let tx = db.transaction_with_behavior(behavior)?;
        let review = events::load(&tx, &self.target.basis.source.proposal)?;
        let target = review
            .applicability(None)
            .target
            .map_err(|why| invalid(&why.to_string()))?;

        if target != self.target {
            return Err(invalid(CHANGED));
        }

        if let Some(existing) = review.preparations.assignments.get(target.number) {
            return match self.intended {
                Some(id) if id != existing.id => Err(invalid(CHANGED)),
                _ => Ok(()),
            };
        }

        let absent = if self.intended.is_some() {
            CHANGED
        } else {
            MISSING
        };

        let snapshot = self.snapshot.ok_or_else(|| invalid(absent))?;
        let decision = target.decision(&snapshot).ok_or_else(|| invalid(MISSING))?;

        if self.intended.as_ref() != Some(&decision.id) {
            return Err(invalid(CHANGED));
        }

        storage::insert(&tx, &target, &decision, &snapshot)?;
        tx.commit()?;
        Ok(())
    }
}
