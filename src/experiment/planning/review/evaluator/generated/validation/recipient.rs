//! A one-call choice from the existing catalog, independent of the draft's
//! methodology seat. No silent substitution after a person picks a profile.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStringExt,
    path::Path,
};

use super::super::super::{Inputs, Preview, journal};
use super::super::{Action, Stage, Terms};
use super::{Basis, Error, Record, Review, invalid};
use crate::experiment::{
    definition::agents::{DraftSettings, Seat},
    planning::{Launches, Settings, journal as planning},
    process,
    store::now_ms,
    worker::Runtime,
};

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The offline client still exercises the complete disclosure and grant path"
    )
)]
impl Preview {
    pub fn validation(
        review: &Review,
        home: &Path,
        choice: Option<&str>,
    ) -> Result<Option<Self>, Error> {
        if review.validation_action()? != Action::Preview(Stage::Validate) {
            return Ok(None);
        }

        let basis = review.preparation_basis()?;
        let db = planning::open(home)?;
        let path = process::search_path();
        let assigned = DraftSettings::load(home, &db, review.draft())?;
        let preferences = &assigned.preferences;
        let prior = &review.preparations.list;
        let controls = super::History::of(prior, &basis)
            .controls
            .ok_or_else(super::damaged)?;
        let saved = &controls.inputs.settings;
        let author = saved
            .reviewer
            .as_ref()
            .map_or(&saved.runtime, |r| &r.runtime)
            .live();
        let mut choices: Vec<_> = preferences.choices(&path).into_iter().collect();
        choices.sort_by_key(|(_, p)| {
            let same_author = author.as_ref().is_some_and(|a| a.model == p.model);
            (same_author, overlaps(prior, &basis, &p.model).len())
        });

        let selected = match choice {
            None => choices.first(),
            Some(profile) => choices.iter().find(|(name, _)| name == profile),
        };

        let (profile, _) = selected.ok_or_else(|| {
            invalid("no available profile for this review. Check agent settings and preview again")
        })?;
        let launch = Launches {
            primary: Box::new(preferences.launch(Seat::ControlReview(profile), &path)?),
            reviewer: None,
        };
        let mut preview = Self::freeze_validation(review, home, profile, launch, path, now_ms()?)?;
        preview.reviewers = choices
            .into_iter()
            .map(|(name, p)| {
                let display = format!(
                    "{} · cost rating {}",
                    p.describe(),
                    preferences.note(&name, &p).cost.name()
                );
                (name, display)
            })
            .collect();
        Ok(Some(preview))
    }

    pub(in super::super::super) fn freeze_validation(
        review: &Review,
        home: &Path,
        profile: &str,
        launch: Launches,
        path: OsString,
        issued_ms: u64,
    ) -> Result<Self, Error> {
        let basis = review.preparation_basis()?;
        let db = planning::open(home)?;
        let assigned = DraftSettings::load(home, &db, review.draft())?;
        let settings = settings(&assigned, profile, &launch, &path)?;
        let (terms, request) = Terms::prepare(
            review,
            Stage::Validate,
            &settings,
            &assigned,
            Some(issued_ms),
        )?;
        let number = journal::next(&db, review.id())?;
        let inputs = Inputs::bound(&basis, number, &request, settings, Some(terms))?;
        Ok(Self {
            basis,
            inputs,
            request,
            earlier: None,
            costs: assigned.preferences.costs(),
            launch,
            path: path.into_vec(),
            reviewers: Vec::new(),
        })
    }

    pub fn reviewers(&self) -> &[(String, String)] {
        &self.reviewers
    }
}

pub fn settings(
    assigned: &DraftSettings,
    profile: &str,
    launch: &Launches,
    path: &OsStr,
) -> Result<Settings, Error> {
    if launch.reviewer.is_some() {
        return Err(invalid("only one reviewer can receive this request"));
    }

    Settings::single(
        assigned,
        Seat::ControlReview(profile),
        &launch.primary,
        path,
    )
}

// Include replacements and failed attempts, even after a profile is removed
// from the local catalog. Never use current settings to infer an old model.
pub fn overlaps(prior: &[Record], basis: &Basis, model: &str) -> Vec<String> {
    let mut roles = Vec::new();

    for record in prior.iter().filter(|r| r.basis == *basis) {
        let settings = &record.inputs.settings;
        let number = record.inputs.number;

        let mut add = |role: &str, runtime: &Runtime, observed: Option<&str>| {
            if runtime.live().is_some_and(|r| r.model == model) || observed == Some(model) {
                roles.push(format!("{role} · preparation {number}"));
            }
        };

        let label = match record.inputs.stage() {
            Some(Stage::Design) => "Contract designer",
            Some(Stage::Controls) => "Control author",
            Some(Stage::Validate) => continue,
            _ => "Evaluator author",
        };

        if let Some(attempt) = &record.attempt {
            let observed = attempt
                .completion
                .as_ref()
                .and_then(|done| done.observation.observed_model.as_deref());
            add(label, &settings.runtime, observed);
        }

        if let (Some(second), Some(recipient)) = (record.second(), &settings.reviewer) {
            let observed = second
                .completion
                .as_ref()
                .and_then(|done| done.observation.observed_model.as_deref());
            add("Control author", &recipient.runtime, observed);
        }
    }

    roles
}
