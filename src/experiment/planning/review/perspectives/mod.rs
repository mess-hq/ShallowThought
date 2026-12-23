//! Ask several agents one question about a settled plan. Each answers from
//! the same frozen input without seeing the others. The answers stay
//! hypotheses and cannot change the plan, its assessment or its approval.

mod contract;
mod dispatch;
mod journal;
mod record;
mod render;
mod roster;
mod terms;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Error, Review, Role, Stamp, planning};
use crate::experiment::{
    definition::agents::{DraftSettings, Seat},
    planning::Grant,
    process, store,
    worker::Launch,
};
use contract::Request;
use record::Inputs;
use terms::Terms;

pub(in crate::experiment::planning) use dispatch::Job;
pub(super) use journal::Rounds;
pub(in crate::experiment) use journal::{held, migrate};
pub(in crate::experiment::planning) use journal::{held_draft, reconcile, settle};
pub(in crate::experiment) use roster::Roster;

impl Review {
    /// A question leaves the plan and its approval alone, so the same
    /// conditions apply to several agents as to one.
    pub fn check_round(&self) -> Result<(), Error> {
        self.check_turn(Role::Ask)?;
        self.rounds.intact()
    }
}

/// Exists only until consent. The rows not chosen are for display alone.
pub(in crate::experiment) struct Preview {
    stamp: Stamp,
    inputs: Inputs,
    request: Request,
    roster: Roster,
    launches: Vec<Launch>,
    path: Vec<u8>,
}

impl Preview {
    pub fn prepare(
        review: &Review,
        home: &Path,
        question: &str,
        roster: Roster,
        names: &[String],
    ) -> Result<Self, Error> {
        let path = process::search_path();
        let settings = DraftSettings::research(home, &planning::open(home)?, review.draft())?;
        let launches = names
            .iter()
            .map(|name| settings.preferences.launch(Seat::Research(name), &path))
            .collect::<Result<Vec<_>, _>>()?;
        Self::freeze(review, home, question, roster, names, launches, path)
    }

    fn freeze(
        review: &Review,
        home: &Path,
        question: &str,
        roster: Roster,
        names: &[String],
        launches: Vec<Launch>,
        path: OsString,
    ) -> Result<Self, Error> {
        review.check_round()?;
        let db = planning::open(home)?;
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let settings = DraftSettings::research(home, &db, review.draft())?;
        let terms = Terms::bind(&settings, &names, &launches, &path)?;
        let request = Request::admissible(review, question)?;
        let inputs = Inputs::new(
            format!("round-{}", store::random_id(&db)?),
            journal::next(&db, review.id())?,
            &request,
            question,
            terms,
        )?;
        Ok(Self {
            stamp: review.stamp(),
            inputs,
            request,
            roster,
            launches,
            path: path.into_vec(),
        })
    }

    pub fn grant(self) -> Result<Submission, Error> {
        Ok(Submission {
            grant: self.inputs.grant(&self.stamp)?,
            stamp: self.stamp,
            inputs: self.inputs,
            launches: self.launches,
            path: self.path,
        })
    }
}

/// The question and terms cross the socket. The owner rebuilds the input
/// from the saved plan and derives every term again.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    stamp: Stamp,
    inputs: Inputs,
    grant: Grant,
    launches: Vec<Launch>,
    path: Vec<u8>,
}

impl Submission {
    pub(in crate::experiment::planning) fn id(&self) -> &str {
        &self.inputs.id
    }
}

#[cfg(test)]
mod tests;
