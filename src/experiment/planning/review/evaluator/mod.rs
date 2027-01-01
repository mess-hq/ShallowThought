//! Preparation saves an inert draft. Only a separately admitted
//! qualification can deliver its bytes to an isolated runner.

mod assignment;
mod basis;
mod contract;
mod correction;
mod dispatch;
mod generated;
mod inputs;
mod journal;
pub(in crate::experiment) mod qualification;
mod record;
mod render;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{Error, Review, Role, decision::Unavailable, invalid, planning, slot_free, stale};
use crate::experiment::{
    definition::agents::{Cost, DraftSettings, Need},
    planning::{Grant, Launches, Settings, hash, settings::Binding},
    process, reviewed_controls,
};
use basis::Basis;
use contract::Request;
use generated::{History, Terms, validation};
use inputs::Inputs;
use record::Record;

pub(in crate::experiment::planning) use dispatch::Job;
pub(in crate::experiment) use generated::{Action, Stage};
pub(super) use journal::Preparations;
pub(in crate::experiment) use journal::{held, migrate};
pub(in crate::experiment::planning) use journal::{held_draft, reconcile, settle};
pub(in crate::experiment) use render::Part;

const NEED: Need = Need::Planner;

impl Review {
    /// A damaged suffix has its own explanation in the requested view.
    pub fn preparation_missing(&self, number: usize) -> bool {
        self.preparations.problem.is_none() && self.preparation(Some(number)).is_none()
    }

    /// Only a numbered read can use a verified prefix after history loss.
    fn preparation(&self, number: Option<usize>) -> Option<&Record> {
        let saved = &self.preparations;

        match number {
            Some(n) => saved.list.get(n.checked_sub(1)?),
            None => saved.list.last().filter(|_| saved.problem.is_none()),
        }
    }

    /// The revision digest also includes the proposal, parent and corrections.
    /// Only the approved plan content identifies a set of controls.
    fn controls_for(&self, record: &Record) -> Option<&'static reviewed_controls::Reviewed> {
        let plan = &self.revision(record.basis.revision)?.plan;
        reviewed_controls::matching(&hash(plan).ok()?)
    }

    /// Everything local that a new preparation needs. Admission checks it
    /// again, together with the slot and the settings.
    fn preparation_basis(&self) -> Result<Basis, Error> {
        let approved = self.handoff().map_err(|reason| match reason {
            Unavailable::Legacy => invalid(
                "this approval has no methodology review. Withdrawal, review and a new decision are required",
            ),
            Unavailable::Unapproved => invalid("approve a supported plan first"),
            Unavailable::Withdrawn => {
                invalid("the approval was withdrawn. Approve a supported plan first")
            }
            other => invalid(&other.to_string()),
        })?;
        self.check_turn(Role::Ask)?;
        self.preparations.intact()?;
        Ok(Basis::of(&approved))
    }

    pub fn check_prepare(&self) -> Result<(), Error> {
        let basis = self.preparation_basis()?;

        if self.prepared() {
            return Err(invalid(
                "this approval already has an evaluator draft. See the evaluator view",
            ));
        }

        if History::of(&self.preparations.list, &basis).attempted {
            return Err(invalid(
                "only the missing author can be requested for this design",
            ));
        }

        Ok(())
    }

    /// The standing approval already has a draft, so asking again opens it.
    pub fn prepared(&self) -> bool {
        self.preparations.problem.is_none()
            && self
                .preparations
                .list
                .iter()
                .rev()
                .any(|r| r.counted() && r.draft.is_some() && r.basis.loss(self).is_none())
    }

    /// Every preparation made under one decision, for whoever retires it.
    pub(super) fn dependents(&self, decision: &str) -> Vec<String> {
        self.preparations
            .list
            .iter()
            .filter(|r| r.basis.decision == decision)
            .map(|r| r.inputs.id.clone())
            .collect()
    }
}

/// Exists only until consent.
pub(in crate::experiment) struct Preview {
    basis: Basis,
    inputs: Inputs,
    request: Request,
    /// How an earlier preparation of this plan ended without a draft.
    earlier: Option<String>,
    costs: BTreeMap<String, Cost>,
    reviewers: Vec<(String, String)>,
    launch: Launches,
    path: Vec<u8>,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    pub fn checks(review: &Review, home: &Path, stage: Stage) -> Result<Self, Error> {
        let launch = Launches::prepare(home, review.draft(), stage.need())?;
        Self::freeze_checks(review, home, stage, launch, process::search_path())
    }

    fn freeze_checks(
        review: &Review,
        home: &Path,
        stage: Stage,
        launch: Launches,
        path: OsString,
    ) -> Result<Self, Error> {
        let basis = review.preparation_basis()?;
        let db = planning::open(home)?;
        let assigned = DraftSettings::preview(home, &db, review.draft(), stage.need(), &path)?;
        let settings = Settings::bind(&assigned, stage.need(), &launch, &path)?;
        let (terms, request) = Terms::prepare(review, stage, &settings, &assigned, None)?;
        let number = journal::next(&db, review.id())?;
        let inputs = Inputs::bound(&basis, number, &request, settings, Some(terms))?;
        Ok(Self {
            basis,
            inputs,
            request,
            earlier: None,
            costs: assigned.preferences.costs(),
            reviewers: Vec::new(),
            launch,
            path: path.into_vec(),
        })
    }

    pub fn prepare(review: &Review, home: &Path) -> Result<Self, Error> {
        review.check_prepare()?;
        let launch = Launches::prepare(home, review.draft(), NEED)?;
        Self::freeze(review, home, launch, process::search_path())
    }

    fn freeze(
        review: &Review,
        home: &Path,
        launch: Launches,
        path: OsString,
    ) -> Result<Self, Error> {
        Self::freeze_author(review, home, launch, path, None)
    }

    pub fn correct(review: &Review, home: &Path, text: &str) -> Result<Self, Error> {
        review.correction_parent()?;
        let launch = Launches::prepare(home, review.draft(), NEED)?;
        Self::freeze_author(review, home, launch, process::search_path(), Some(text))
    }

    fn freeze_author(
        review: &Review,
        home: &Path,
        launch: Launches,
        path: OsString,
        change: Option<&str>,
    ) -> Result<Self, Error> {
        let approved = review.handoff().map_err(|_| stale())?;
        let db = planning::open(home)?;
        let assigned = DraftSettings::preview(home, &db, review.draft(), NEED, &path)?;
        let settings = Settings::bind(&assigned, NEED, &launch, &path)?;
        let request = review.author_request(change)?;
        let basis = Basis::of(&approved);
        let inputs = Inputs::new(&basis, journal::next(&db, review.id())?, &request, settings)?;
        Ok(Self {
            basis,
            inputs,
            request,
            earlier: review.preparations.list.last().map(|r| r.outcome(review)),
            costs: assigned.preferences.costs(),
            reviewers: Vec::new(),
            launch,
            path: path.into_vec(),
        })
    }

    pub fn grant(self) -> Result<Submission, Error> {
        Ok(Submission {
            version: self.request.version,
            grant: self.inputs.grant(&self.basis)?,
            basis: self.basis,
            inputs: self.inputs,
            launch: self.launch,
            path: self.path,
        })
    }
}

/// The approval and terms cross the socket. The owner rebuilds the input
/// from the saved plan and derives everything else again.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    version: u32,
    basis: Basis,
    inputs: Inputs,
    grant: Grant,
    launch: Launches,
    path: Vec<u8>,
}

impl Submission {
    pub(in crate::experiment::planning) fn id(&self) -> &str {
        &self.inputs.id
    }

    fn binding(&self, home: &Path) -> Binding {
        Binding {
            home: home.into(),
            draft: self.basis.source.draft.clone(),
            need: self.inputs.need(),
            approved: self.inputs.settings.clone(),
        }
    }

    fn check(&self, home: &Path, db: &Connection, review: &Review) -> Result<Request, Error> {
        // A new decision on the same plan is not the one on screen.
        let basis = Basis::of(&review.handoff().map_err(|_| stale())?);

        if self.basis != basis {
            return Err(stale());
        }

        review.preparation_basis()?;
        slot_free(db)?;
        let number = journal::next(db, review.id())?;

        if self.inputs.number != number {
            return Err(invalid(
                "another evaluator preparation was saved. Reload and preview again",
            ));
        }

        let inputs = &self.inputs;
        let stage = inputs.stage();
        let need = inputs.need();
        let profile = &inputs.settings.profile;

        // An older client could offer a grant for an undersized suite.
        // Check local eligibility before resolving its recipient.
        if stage == Some(Stage::Validate)
            && review.validation_action()? != Action::Preview(Stage::Validate)
        {
            return Err(invalid(
                "no new control review is available. See the checks view",
            ));
        }

        let current = if stage == Some(Stage::Validate) {
            DraftSettings::load(home, db, review.draft())?
        } else {
            DraftSettings::confirmed(home, db, review.draft(), need, profile)?
        };

        let settings =
            inputs.settings_for(&current, &self.launch, OsStr::from_bytes(&self.path))?;

        let (expected, request) = if let Some(stage) = stage {
            let issued = inputs
                .generated
                .as_ref()
                .and_then(|terms| terms.validation.as_ref())
                .map(|v| v.issued_ms);
            let (terms, request) = Terms::prepare(review, stage, &settings, &current, issued)?;
            (
                Inputs::bound(&basis, number, &request, settings, Some(terms))?,
                request,
            )
        } else {
            let request = review.author_request(
                inputs
                    .correction
                    .as_ref()
                    .map(|change| change.instruction.as_str()),
            )?;
            (Inputs::new(&basis, number, &request, settings)?, request)
        };

        if self.version != request.version
            || expected.settings.seconds > process::BUDGET.as_secs()
            || *inputs != expected
            || self.grant != expected.grant(&basis)?
        {
            return Err(invalid(
                "agent settings or preview changed. Reload and preview again",
            ));
        }

        if stage != Some(Stage::Validate) {
            current.pin(db)?;
        }

        Ok(request)
    }
}

#[cfg(test)]
mod tests;
