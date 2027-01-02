//! The frozen proposal is v1. Review is a separate sequence of local
//! decisions and turns under explicit grants. A read verifies the source
//! and replays that sequence without a checkout, service or operator file.

mod attempt;
mod calls;
mod continuation;
mod contract;
pub(in crate::experiment) mod decision;
mod desktop;
pub(in crate::experiment) mod evaluator;
mod journal;
mod method;
pub(in crate::experiment) mod perspectives;
pub(super) mod progress;
mod render;
mod standing;
mod turns;

use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    Brief, Error, History,
    contract::{Answer, Proposal},
    hash,
    head::{Position, position},
    invalid,
    inventory::{Excerpt, MAX_SELECTED},
    journal as planning,
    record::Record,
};
use calls::Intent;
use continuation::Permit;
use decision::Decision;
use evaluator::Preparations;
use journal::Link;
use perspectives::Rounds;
use turns::{Mark, Turn};

pub(in crate::experiment::planning) use calls::Job;
pub(in crate::experiment) use calls::Preview;
pub(crate) use calls::Submission;
pub(in crate::experiment::planning) use continuation::Continuation;
pub(in crate::experiment) use contract::Role;
#[cfg(test)]
pub(in crate::experiment) use decision::Choice;
pub(in crate::experiment) use journal::migrate;
pub(super) use journal::{active, has_history, orphaned, reconcile, settle};
pub(super) use method::INSTRUCTIONS;
pub(in crate::experiment) use standing::Standing;
#[cfg(test)]
pub(in crate::experiment) use tests::methodology::seed;

/// Resolves the exact original record, including the validated reply.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Source {
    pub proposal: String,
    pub number: i64,
    pub record_sha256: String,
    pub draft: String,
    pub draft_revision: i64,
    pub brief_sha256: String,
    pub review_required: bool,
    pub inventory_sha256: String,
    pub selected_sha256: String,
}

/// No time, discussion, summary or human decision participates in this
/// identity. The serialized field order is part of plan identity v1.
#[derive(Serialize)]
struct Identity<'a> {
    version: u32,
    source: &'a Source,
    parent_sha256: Option<&'a str>,
    corrections: &'a [String],
    plan: &'a Proposal,
}

pub(in crate::experiment) struct Revision {
    pub plan: Proposal,
    pub corrections: Vec<String>,
    pub sha256: String,
}

impl Revision {
    fn new(
        source: &Source,
        parent: Option<&Self>,
        corrections: Vec<String>,
        plan: Proposal,
    ) -> Result<Self, Error> {
        let sha256 = hash(&Identity {
            version: 1,
            source,
            parent_sha256: parent.map(|p| p.sha256.as_str()),
            corrections: &corrections,
            plan: &plan,
        })?;
        Ok(Self {
            plan,
            corrections,
            sha256,
        })
    }
}

/// A confirmation also binds the last event. Withdrawing and reapproving
/// the very same plan must invalidate every outstanding preview.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Stamp {
    source: Source,
    revision: usize,
    plan_sha256: String,
    previous: Option<Link>,
}

pub(in crate::experiment) struct Review {
    source: Source,
    brief: String,
    selected: Vec<Excerpt>,
    original: Revision,
    changes: Vec<Revision>,
    clarifications: Vec<String>,
    turns: Vec<Turn>,
    decisions: Vec<(Decision, Link)>,
    tip: Option<Link>,
    requires_v2: bool,
    permit: Option<Permit>,
    skipped: Option<continuation::Reason>,
    initial_review_expired: bool,
    position: Position,
    offline: bool,
    awaiting_intent: bool,
    rounds: Rounds,
    preparations: Preparations,
    /// A later damaged or unsupported event leaves a readable prefix,
    /// never an eligible approval or a place to append.
    problem: Option<String>,
}

impl Review {
    pub fn load(home: &Path, id: &str) -> Result<Self, Error> {
        History::by_id(home, id)?
            .review
            .ok_or_else(|| invalid("this request produced no plan"))
    }

    pub fn id(&self) -> &str {
        &self.source.proposal
    }

    pub fn draft(&self) -> &str {
        &self.source.draft
    }

    pub fn current(&self) -> bool {
        self.position == Position::Current
    }

    pub fn cancellable(&self) -> Option<&str> {
        self.pending()
            .filter(|t| !self.offline && t.mark.is_none())
            .map(Turn::id)
            .or_else(|| self.rounds.cancellable(self.offline))
            .or_else(|| self.preparations.cancellable(self.offline))
    }

    pub fn unsettled(&self) -> Option<&str> {
        self.pending()
            .filter(|t| self.offline || t.mark == Some(Mark::Lost))
            .map(Turn::id)
            .or_else(|| self.rounds.unsettled(self.offline))
            .or_else(|| self.preparations.unsettled(self.offline))
    }

    pub(super) fn provider_pending(&self) -> bool {
        !self.offline
            && (self.pending().is_some()
                || self.rounds.open()
                || self.preparations.blocks(self.offline))
    }

    pub(super) fn read(
        db: &Connection,
        record: &Record,
        sha256: &str,
        position: Position,
    ) -> Result<Option<Self>, Error> {
        let Some(Answer::Proposal(plan)) = record.answer() else {
            return Ok(None);
        };
        let i = &record.inputs;
        let brief = Brief::recorded(&i.brief)?;
        let source = Source {
            proposal: i.id.clone(),
            number: i.number,
            record_sha256: sha256.to_owned(),
            draft: i.draft_id.clone(),
            draft_revision: i.revision,
            brief_sha256: i.brief_sha256.clone(),
            review_required: brief.review_required(),
            inventory_sha256: i.snapshot_sha256.clone(),
            selected_sha256: hash(&record.selected)?,
        };
        let mut review = Self {
            original: Revision::new(&source, None, Vec::new(), *plan)?,
            source,
            brief: i.brief.clone(),
            selected: record.selected.clone(),
            position,
            changes: Vec::new(),
            turns: Vec::new(),
            clarifications: Vec::new(),
            decisions: Vec::new(),
            tip: None,
            requires_v2: record.version >= 2,
            permit: Permit::proposal(record, sha256),
            skipped: None,
            initial_review_expired: false,
            rounds: Rounds::default(),
            preparations: Preparations::default(),
            offline: false,
            awaiting_intent: false,
            problem: None,
        };

        if let Err(error) = journal::replay(db, &mut review) {
            review.problem = Some(error.to_string());
        }

        // A round can name only a revision that the events above produced,
        // and a preparation only a decision among them.
        let rounds = Rounds::read(db, &review);
        review.rounds = rounds;
        let preparations = Preparations::read(db, &review);
        review.preparations = preparations;
        Ok(Some(review))
    }

    pub(super) fn check_owner(&mut self, home: &Path) -> Result<(), Error> {
        use crate::experiment::service;
        // Only the instance that recorded an intent can deliver its reply.
        // Recovery may stop on a different journal before marking this loss.
        let provider = self
            .pending()
            .map(|turn| turn.intent.owner.as_str())
            .or_else(|| self.rounds.pending_owner())
            .or_else(|| self.preparations.pending_owner());
        let open = provider.is_some() || self.preparations.open();
        self.offline = open
            && (service::owner_absent(home)?
                || provider.is_some_and(|owner| service::owner_replaced(home, owner)));

        // Keep this hint inside the journal read transaction. After it closes
        // the owner could commit a review intent and die before we render.
        self.awaiting_intent = self.current()
            && self
                .permit
                .as_ref()
                .is_some_and(|p| p.awaiting_intent(home));
        Ok(())
    }

    pub fn number(&self) -> usize {
        1 + self.changes.len()
    }

    fn latest(&self) -> &Revision {
        self.changes.last().unwrap_or(&self.original)
    }

    fn revision(&self, number: usize) -> Option<&Revision> {
        if number == 1 {
            return Some(&self.original);
        }

        self.changes.get(number.checked_sub(2)?)
    }

    fn pending(&self) -> Option<&Turn> {
        self.turns
            .last()
            .filter(|t| self.problem.is_none() && t.held())
    }

    fn stamp(&self) -> Stamp {
        Stamp {
            source: self.source.clone(),
            revision: self.number(),
            plan_sha256: self.latest().sha256.clone(),
            previous: self.tip.clone(),
        }
    }

    /// Today's limits apply to new disclosures and never to old records.
    fn disclosable(&self) -> Result<(), Error> {
        if Brief::frozen(&self.brief).is_err()
            || self.selected.len() > MAX_SELECTED
            || !self.selected.iter().all(Excerpt::admissible)
        {
            return Err(invalid(
                "the frozen material no longer meets disclosure limits. Review locally or request a fresh proposal",
            ));
        }

        Ok(())
    }

    fn intact(&self) -> Result<(), Error> {
        match &self.problem {
            Some(reason) => Err(invalid(reason)),
            None => Ok(()),
        }
    }

    fn writable(&self) -> Result<(), Error> {
        self.intact()?;

        match &self.position {
            Position::Current => Ok(()),
            Position::Historical => Err(invalid("historical proposal. Reload the current draft")),
            Position::Unknown(reason) => Err(invalid(reason)),
        }
    }
}

/// One slot serves every kind of call. Check all of them inside the write
/// transaction that admits the next one.
fn slot_free(db: &Connection) -> Result<(), Error> {
    if planning::fetch(db, None, None)?.is_some()
        || active(db)?.is_some()
        || perspectives::held(db)?
        || evaluator::held(db)?
    {
        return Err(invalid("another request holds the execution slot"));
    }

    Ok(())
}

pub(super) fn damaged() -> Error {
    invalid(
        "damaged review history. Preserve the private records. Only the verified prefix is shown",
    )
}

fn stale() -> Error {
    invalid("draft, proposal, plan or review decision changed. Reload before confirming again")
}

#[cfg(test)]
mod tests;
