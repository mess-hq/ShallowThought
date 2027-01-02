//! Read-only projections of the same frozen inputs and verified records used
//! by the owner. No launch paths, mutable grant or terminal markup cross over.

use super::{
    Brief, Error, GRANT, History, Origin, Preview, Runtime,
    contract::{Answer, Request, Role, Validation},
    hash, invalid,
    record::{Completion, Stop},
    review::{self, Standing, desktop::Plan},
};
use crate::experiment::{
    investigation::research::FailureKind,
    worker::{Observation, Usage},
};

#[derive(Debug, serde::Serialize)]
pub struct Agent {
    pub profile: String,
    pub assignment: String,
    pub cli_version: String,
    pub cost_rating: &'static str,
    pub warning: Option<&'static str>,
}

impl Agent {
    pub(in crate::experiment) fn configured(
        profile: &str,
        runtime: &Runtime,
        cost: super::Cost,
    ) -> Result<Self, Error> {
        let live = runtime.live().ok_or_else(super::settings::unbound)?;
        Ok(Self {
            profile: profile.into(),
            assignment: runtime.description(),
            cli_version: live.cli_version.into(),
            cost_rating: cost.name(),
            warning: live.policy.and_then(|policy| policy.disclosure()),
        })
    }
}

#[derive(Debug)]
pub struct Disclosure {
    pub id: String,
    pub revision: i64,
    pub grant: &'static str,
    pub calls: usize,
    pub seconds: u64,
    pub planner: Agent,
    pub reviewer: Agent,
    pub question: String,
    pub escaped_question: Option<String>,
    pub brief: String,
    pub planner_instructions: String,
    pub review_instructions: &'static str,
    pub planner_input: String,
    pub planner_schema: &'static str,
    pub review_schema: &'static str,
}

impl Preview {
    pub(in crate::experiment) fn disclosure(&self) -> Result<Disclosure, Error> {
        let i = &self.inputs;
        let reviewer = i.reviewer.as_ref().ok_or_else(super::settings::unbound)?;

        let brief = Brief::frozen(&i.brief)?;

        if i.origin != Origin::Typed
            || i.directory.is_some()
            || i.directory_id.is_some()
            || brief.context().is_some()
            || brief.review_required()
            || i.attachments.is_some()
            || i.inventory.inspected
            || !i.inventory.entries.is_empty()
            || !self.excerpts.is_empty()
            || i.number != 1
            || self.standing != Standing::Absent
        {
            return Err(invalid("Start with a new standalone question."));
        }

        let planner = Request::new(Role::Propose, &i.brief, &i.inventory, &[]);
        let visible = crate::experiment::escape::displayed(brief.question());
        Ok(Disclosure {
            id: i.id.clone(),
            revision: i.revision,
            grant: GRANT,
            calls: i.calls,
            seconds: i.seconds,
            planner: self.agent(&i.profile, &i.runtime)?,
            reviewer: self.agent(&reviewer.profile, &reviewer.runtime)?,
            question: brief.question().into(),
            escaped_question: (visible != brief.question()).then_some(visible),
            brief: i.brief.clone(),
            planner_input: serde_json::to_string(&planner)?,
            planner_instructions: planner.instructions,
            review_instructions: review::INSTRUCTIONS,
            planner_schema: Role::Propose.schema(),
            review_schema: review::Role::Methodology.schema(),
        })
    }

    /// Re-freezing must reproduce every grant input except the newly
    /// allocated request ID. Consent consumes the original, never the probe.
    pub(in crate::experiment) fn still_current(
        &self,
        id: &str,
        mut fresh: Self,
    ) -> Result<bool, Error> {
        fresh.inputs.id.clone_from(&self.inputs.id);
        Ok(id == self.inputs.id
            && self.standing == fresh.standing
            && self.costs == fresh.costs
            && hash(&self.inputs)? == hash(&fresh.inputs)?)
    }

    pub(super) fn agent(&self, profile: &str, runtime: &Runtime) -> Result<Agent, Error> {
        Agent::configured(
            profile,
            runtime,
            self.costs.get(profile).copied().unwrap_or_default(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Admitted,
    Planning,
    PlanSaved,
    Reviewing,
    Changing,
    Cancelling,
    Supported,
    ChangesNeeded,
    Clarification,
    ReviewMissing,
    Refused,
    Stopped,
    Uncertain,
    Unconfirmed,
}

/// Labels are application text. Bodies are always plain attributed prose.
#[derive(Debug)]
pub struct Section {
    pub label: String,
    pub body: String,
}

impl Section {
    pub(super) fn new(label: impl Into<String>, body: &str) -> Self {
        Self {
            label: label.into(),
            body: body.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Selection {
    #[default]
    Latest,
    Earlier(usize),
}

#[derive(Debug)]
pub struct Reading {
    pub id: String,
    pub follow_up: Option<String>,
    pub question: String,
    pub phase: Phase,
    pub detail: String,
    pub plan: Option<Plan>,
}

impl Reading {
    pub(in crate::experiment) fn refused(id: &str, text: &str) -> Self {
        Self {
            id: id.into(),
            follow_up: None,
            question: text.into(),
            phase: Phase::Refused,
            detail: "This request was not admitted. Reopen the window to see the current draft or investigation.".into(),
            plan: None,
        }
    }

    pub(in crate::experiment) fn unconfirmed(
        id: &str,
        text: &str,
        last_review: Option<&str>,
    ) -> Self {
        let mut detail = String::from("The saved request could not be verified.");

        if let Some(request) = last_review {
            detail.push_str(&format!(" This window last requested {request}."));
        }

        if text.is_empty() {
            detail.push_str(" The original question is unavailable.");
        }

        detail.push_str(" It may have reached a provider and incurred charges. Preserve the private history. Do not retry.");
        Self {
            id: id.into(),
            follow_up: None,
            question: text.into(),
            phase: Phase::Unconfirmed,
            detail,
            plan: None,
        }
    }
}

impl History {
    pub(in crate::experiment) fn reading(&self) -> Result<Reading, Error> {
        self.reading_at(Selection::Latest, None)
    }

    pub(in crate::experiment) fn standalone(&self) -> bool {
        let i = &self.record.inputs;
        i.origin == Origin::Typed
            && i.number == 1
            && i.directory.is_none()
            && i.directory_id.is_none()
            && i.attachments.is_none()
            && !i.inventory.inspected
            && i.inventory.entries.is_empty()
            && self.record.selected.is_empty()
            && Brief::recorded(&i.brief).is_ok_and(|b| b.context().is_none())
    }

    pub(in crate::experiment) fn reading_at(
        &self,
        selection: Selection,
        follow_up: Option<&str>,
    ) -> Result<Reading, Error> {
        let i = &self.record.inputs;
        let question = Brief::recorded(&i.brief)?;

        let (phase, detail, mut plan) = if let Some(review) = &self.review {
            let (phase, detail, plan) = review.reading(selection, follow_up, self.standalone())?;
            (phase, detail, Some(plan))
        } else if let Some(Answer::Clarification { question, why }) = self.record.answer() {
            (
                Phase::Clarification,
                format!(
                    "{question}\n{why}\nYou can copy your question, but you can’t edit it or reply here. \
                     A new request would need the detail above. There is no plan to accept or review."
                ),
                None,
            )
        } else {
            let (phase, detail) = self.planning_status();
            (phase, detail, None)
        };

        if let Some(p) = &mut plan
            && p.revision == 1
            && let Some(call) = self.original_call()
        {
            p.calls.insert(0, call);
        }

        Ok(Reading {
            id: i.id.clone(),
            follow_up: follow_up.and_then(visible_follow_up).map(str::to_owned),
            question: question.question().into(),
            phase,
            detail,
            plan,
        })
    }

    fn original_call(&self) -> Option<Section> {
        let i = &self.record.inputs;
        let attempt = self.record.attempts.last()?;
        let observation = attempt.completion.as_ref().map(|c| &c.observation);
        Some(Section::new(
            "Original planner",
            &format!(
                "{} · {}\n{} · {}",
                i.profile,
                i.runtime.description(),
                attempt.id,
                charges(observation)
            ),
        ))
    }

    fn planning_status(&self) -> (Phase, String) {
        let stop = match self.stop() {
            Some(Stop::Uncertain) => {
                return (
                    Phase::Uncertain,
                    "The owner was lost or cleanup is uncertain. Planning may have incurred charges. Do not retry.".into(),
                );
            }
            Some(Stop::Cancelled) if self.record.outstanding() => {
                return (Phase::Cancelling, "Waiting for the planner to stop.".into());
            }
            Some(Stop::Cancelled) => "Planning was cancelled.",
            Some(Stop::Expired) => "The shared deadline expired.",
            Some(Stop::Interrupted) => "The owner stopped before dispatch.",
            Some(Stop::Accounted) => {
                "The missing call was accounted for. Its result and cost remain unknown."
            }
            None => return self.attempt_status(),
        };

        (Phase::Stopped, stop.into())
    }

    fn attempt_status(&self) -> (Phase, String) {
        let Some(attempt) = self.record.attempts.last() else {
            return (
                Phase::Admitted,
                "The owner saved the request. Waiting for a planning attempt.".into(),
            );
        };
        let Some(done) = &attempt.completion else {
            return (
                Phase::Planning,
                "The planning attempt is recorded. Waiting for a proposal or a clarification."
                    .into(),
            );
        };

        if self.record.next().is_some() {
            return (
                Phase::Planning,
                "Selection finished. Waiting for the planning attempt.".into(),
            );
        }

        if let Some(reason) = done.unsent() {
            return (Phase::Stopped, reason.into());
        }

        let reason = match (&done.message, &done.validation) {
            (Err(reason), _) => format!("The planner returned no usable reply. {reason}."),
            (_, Validation::Oversized) => "The planning reply exceeded the size limit.".into(),
            _ => "The reply did not pass the planning checks. No valid proposal was saved.".into(),
        };

        (Phase::Stopped, reason)
    }
}

impl<V> Completion<V> {
    // An authentication error from a running worker is different from a
    // failed login check that withheld the prompt before launch.
    pub(super) fn unsent(&self) -> Option<&'static str> {
        if self.preflight_confirmed == Some(false) {
            Some("The login check failed. No prompt was sent.")
        } else if matches!(self.message, Err(FailureKind::Launch)) {
            Some("The model command did not start. No prompt was sent.")
        } else {
            None
        }
    }
}

// Even an unreadable bookmark holds the plan. Only a well-formed ID may
// be displayed or identified as belonging to a different request.
pub(super) fn visible_follow_up(id: &str) -> Option<&str> {
    (id.starts_with("review-") && super::request_id(id)).then_some(id)
}

pub(super) fn charges(observation: Option<&Observation>) -> String {
    let usage = Usage::describe(observation.and_then(|o| o.usage));

    match observation.and_then(|o| o.estimated_cost_usd.as_ref()) {
        Some(estimate) => {
            format!("{usage} · provider estimate USD {estimate} · billed cost unknown")
        }
        None => format!("{usage} · billed cost unknown"),
    }
}

pub(in crate::experiment) fn question_calls() -> usize {
    super::calls(&super::Inventory::default())
}
