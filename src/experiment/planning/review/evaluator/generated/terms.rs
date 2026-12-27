//! A generated contract never enters the reviewed registry. The second
//! consent names its exact private origin and both independent disclosures.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    super::{
        Basis, Error, Inputs, Record, Request, Review, invalid, record::damaged, reviewed_controls,
    },
    History,
    history::Binding,
    validation::{Authority, GrantUse},
};
use crate::experiment::{
    definition::agents::{Cost, DraftSettings, Need},
    planning::{Settings, digest, hash, review::Link, sha256},
    process,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Action {
    Ordinary,
    Read,
    Preview(Stage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Stage {
    Design,
    Both,
    Evaluator,
    Controls,
    Validate,
}

impl Stage {
    pub fn version(self) -> u32 {
        if self == Self::Validate { 4 } else { 3 }
    }

    pub fn need(self) -> Need {
        match self {
            Self::Design | Self::Evaluator => Need::Planner,
            Self::Both => Need::Both,
            Self::Controls | Self::Validate => Need::Reviewer,
        }
    }

    pub fn grant(self) -> &'static str {
        match self {
            Self::Design => "evaluation-design-v1",
            Self::Both => "evaluation-authors-v1",
            Self::Evaluator => "evaluation-evaluator-retry-v1",
            Self::Controls => "evaluation-controls-retry-v1",
            Self::Validate => "evaluation-control-review-v1",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Design => "Contract designer",
            Self::Both => "Evaluator and control authors",
            Self::Evaluator => "Evaluator author only",
            Self::Controls => "Control author only",
            Self::Validate => "Independent control reviewer",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Terms {
    pub stage: Stage,
    pub review_head: Link,
    pub agents_revision: i64,
    pub previous_sha256: Option<String>,
    pub interface: Option<Binding>,
    pub second: Option<Prompt>,
    pub shared_model: bool,
    pub parallel: usize,
    pub ratings: Vec<Cost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<Authority>,
}

impl Terms {
    pub fn prepare(
        review: &Review,
        stage: Stage,
        settings: &Settings,
        assigned: &DraftSettings,
        issued_ms: Option<u64>,
    ) -> Result<(Self, Request), Error> {
        if stage != Stage::Validate
            && review.checks_action(stage == Stage::Design && review.has_design())?
                != Action::Preview(stage)
        {
            return Err(invalid(
                "the next assignment changed. Reload and preview again",
            ));
        }

        review.disclosable()?;
        let basis = Basis::of(&review.handoff().map_err(|_| damaged())?);
        let prior = &review.preparations.list;
        let history = History::of(prior, &basis);

        let (validation, request) = if stage == Stage::Validate {
            let (authority, request) = Authority::derive(
                review,
                prior,
                &basis,
                settings,
                issued_ms.ok_or_else(damaged)?,
                GrantUse::Fresh,
            )?;
            (Some(authority), request)
        } else {
            let original = Request::new(review, basis.revision).ok_or_else(damaged)?;
            (None, history.request(original, stage)?)
        };

        let (parallel, ratings) = recipients(settings, assigned);
        let terms = Self {
            stage,
            review_head: review.tip.clone().ok_or_else(damaged)?,
            agents_revision: assigned.revision(),
            previous_sha256: previous(prior)?,
            interface: binding(&history, stage),
            second: Prompt::second(stage, &request)?,
            shared_model: shared_model(&history, stage, settings, validation.as_ref()),
            validation,
            parallel,
            ratings,
        };
        Ok((terms, request))
    }

    pub fn unchanged(&self, settings: &Settings, assigned: &DraftSettings) -> bool {
        let (parallel, ratings) = recipients(settings, assigned);
        self.agents_revision == assigned.revision()
            && self.parallel == parallel
            && self.ratings == ratings
    }

    pub fn consistent(&self, settings: &Settings) -> bool {
        let both = self.stage == Stage::Both;
        settings.consistent(self.stage.need(), false)
            && self.validation.is_some() == (self.stage == Stage::Validate)
            && self.agents_revision >= 0
            && settings.seconds <= process::BUDGET.as_secs()
            && self.ratings.len() == 1 + usize::from(both)
            && (1..=self.ratings.len()).contains(&self.parallel)
            && self.second.is_some() == both
            && self.interface.is_some() == (self.stage != Stage::Design)
            && self.previous_sha256.as_deref().is_none_or(sha256)
            && self.review_head.number > 0
            && sha256(&self.review_head.sha256)
    }

    pub fn recorded(
        &self,
        review: &Review,
        basis: &Basis,
        prior: &[Record],
        settings: &Settings,
    ) -> Result<Request, Error> {
        let history = History::of(prior, basis);
        let redesign = self.stage == Stage::Design && history.design.is_some();

        let request = if let Some(saved) = &self.validation {
            let (expected, request) = Authority::derive(
                review,
                prior,
                basis,
                settings,
                saved.issued_ms,
                GrantUse::Recorded,
            )?;

            if expected != *saved {
                return Err(damaged());
            }

            request
        } else {
            if history.next(redesign)? != Some(self.stage) {
                return Err(damaged());
            }

            let original = Request::new(review, basis.revision).ok_or_else(damaged)?;
            history.request(original, self.stage)?
        };

        if prior.last().is_some_and(Record::held)
            || self.previous_sha256 != previous(prior)?
            || self.interface != binding(&history, self.stage)
            || self.shared_model
                != shared_model(&history, self.stage, settings, self.validation.as_ref())
            || self.second != Prompt::second(self.stage, &request)?
        {
            return Err(damaged());
        }

        Ok(request)
    }

    /// A later discussion can extend the journal. The head that consent
    /// saw must still belong to the same approval in that verified chain.
    pub fn verify_head(
        &self,
        db: &Connection,
        review: &Review,
        basis: &Basis,
    ) -> Result<(), Error> {
        let head = &self.review_head;
        let decision = review
            .decisions
            .iter()
            .rev()
            .find(|(_, link)| link.number <= head.number);
        let included = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM review_events
                WHERE proposal=? AND number=? AND sha256=?)",
            (review.id(), head.number, &head.sha256),
            |r| r.get::<_, bool>(0),
        )?;
        let verified = included
            && review
                .tip
                .as_ref()
                .is_some_and(|tip| head.number <= tip.number)
            && decision.is_some_and(|(d, _)| d.id == basis.decision);

        if verified { Ok(()) } else { Err(damaged()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Prompt {
    pub stdin_sha256: String,
    pub schema_sha256: String,
}

impl Prompt {
    fn second(stage: Stage, first: &Request) -> Result<Option<Self>, Error> {
        if stage != Stage::Both {
            return Ok(None);
        }

        let request = first.clone().controls()?;
        Ok(Some(Self {
            stdin_sha256: hash(&request)?,
            schema_sha256: digest(request.schema.as_bytes()),
        }))
    }

    pub fn matches(&self, request: &Request) -> Result<bool, Error> {
        Ok(self.stdin_sha256 == hash(request)?
            && self.schema_sha256 == digest(request.schema.as_bytes()))
    }
}

impl Review {
    pub fn checks_action(&self, redesign: bool) -> Result<Action, Error> {
        let approved = self.preparation_basis()?;
        let plan = &self.latest().plan;

        if let Some(registered) = reviewed_controls::matching(&hash(plan)?) {
            registered.verified().map_err(invalid)?;
            return Ok(if self.prepared() {
                Action::Read
            } else {
                Action::Ordinary
            });
        }

        let history = History::of(&self.preparations.list, &approved);
        Ok(history
            .next(redesign)?
            .map_or(Action::Read, Action::Preview))
    }

    pub(in super::super) fn has_design(&self) -> bool {
        self.handoff().is_ok_and(|approval| {
            History::of(&self.preparations.list, &Basis::of(&approval))
                .design
                .is_some()
        })
    }
}

impl Inputs {
    pub(in super::super) fn stage(&self) -> Option<Stage> {
        self.generated.as_ref().map(|t| t.stage)
    }

    pub(in super::super) fn need(&self) -> Need {
        self.stage().map_or(Need::Planner, Stage::need)
    }
}

fn recipients(settings: &Settings, assigned: &DraftSettings) -> (usize, Vec<Cost>) {
    let preferences = &assigned.preferences;
    let mut ratings = vec![preferences.cost(&settings.profile)];

    if let Some(second) = &settings.reviewer {
        ratings.push(preferences.cost(&second.profile));
    }

    let parallel = preferences.parallel().unwrap_or(1) as usize;
    (parallel.min(ratings.len()), ratings)
}

// On a retry, compare with the recipient of the counted result. Today's
// profile for that seat may have changed or disappeared altogether.
fn shared_model(
    history: &History<'_>,
    stage: Stage,
    settings: &Settings,
    validation: Option<&Authority>,
) -> bool {
    let peer = match stage {
        Stage::Design => None,
        Stage::Validate => return validation.is_some_and(|v| !v.overlaps.is_empty()),
        Stage::Both => settings.reviewer.as_ref().map(|r| &r.runtime),
        Stage::Controls => history.evaluator.map(|r| &r.inputs.settings.runtime),
        Stage::Evaluator => history.controls.map(|r| {
            let saved = &r.inputs.settings;
            saved
                .reviewer
                .as_ref()
                .map_or(&saved.runtime, |c| &c.runtime)
        }),
    };

    settings
        .runtime
        .live()
        .zip(peer.and_then(|r| r.live()))
        .is_some_and(|(first, second)| first.model == second.model)
}

fn previous(prior: &[Record]) -> Result<Option<String>, Error> {
    let Some(last) = prior.last() else {
        return Ok(None);
    };

    // Preview may be offline. A successor always closes an abandoned
    // reservation before admitting work. Predict only that one transition.
    if last.held() && !last.outstanding() {
        let mut interrupted = last.clone();
        interrupted.stop = last.interrupted();
        return hash(&interrupted).map(Some);
    }

    hash(last).map(Some)
}

fn binding(history: &History<'_>, stage: Stage) -> Option<Binding> {
    if stage == Stage::Design {
        return None;
    }

    history.contract().map(|c| c.binding.clone())
}
