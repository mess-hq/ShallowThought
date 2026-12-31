//! The request is public. Its association with a particular run and
//! attempt stays with the owner. Both links are recomputed on every read.

use serde::{Deserialize, Serialize};

use super::super::{Spec, evidence::Finding, valid_attempt_id};
use super::{
    Delivery, Disposition, Error, LIMIT, Reply, Request, Stage, digest, director::Charge,
    reply::Invalid, worker,
};
use crate::experiment::{
    evaluate::{Contract, Evaluation, Step},
    process::Status,
};

#[derive(Clone, Copy)]
pub(in crate::experiment) struct Context<'a> {
    pub run_id: &'a str,
    pub plan_id: &'a str,
    pub deadline_ms: u64,
    pub parent_attempt_id: &'a str,
    pub previous_response_id: Option<&'a str>,
}

impl<'a> Context<'a> {
    pub fn at(
        run_id: &'a str,
        plan_id: &'a str,
        deadline_ms: u64,
        turns: &'a [Attempt],
        round: usize,
        parent: impl FnOnce(Step) -> Option<&'a str>,
    ) -> Result<Self, Error> {
        let invalid = || Error::Invalid("missing research parent attempt".into());
        let mode = Evaluation::PROBES.get(round).ok_or_else(invalid)?;

        // A request for a rival and the ensuing worker share a candidate
        // observation. Their sequential replies still form a single chain.
        let previous_response_id = turns
            .last()
            .map(|a| {
                a.completion
                    .as_ref()
                    .map(|c| c.response_id.as_str())
                    .ok_or_else(invalid)
            })
            .transpose()?;

        Ok(Self {
            run_id,
            plan_id,
            deadline_ms,
            previous_response_id,
            parent_attempt_id: parent(mode.checks().1).ok_or_else(invalid)?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Attempt {
    pub id: String,
    pub owner: String,
    pub started_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_attempt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_response_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    billed_cost: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charge: Option<Charge>,
    pub parent_observation_sha256: String,
    pub request: Request,
    pub request_id: String,
    pub completion: Option<Completion>,
}

impl Attempt {
    pub fn new(
        context: Context<'_>,
        spec: &Spec,
        contract: &Contract,
        finding: &Finding,
        id: String,
        owner: &str,
        started_unix_ms: u64,
    ) -> Result<Self, Error> {
        let remaining = context
            .deadline_ms
            .checked_sub(started_unix_ms)
            .filter(|n| *n > 0)
            .ok_or(Error::DeadlineExpired)?;
        let parent = finding
            .observations
            .last()
            .ok_or_else(|| Error::Invalid("missing research parent".into()))?;
        let request = Request::bounded(spec, contract, finding, remaining)?
            .ok_or_else(|| Error::Invalid("research request exceeds limit".into()))?;
        let parent_observation_sha256 = digest(&serde_json::to_vec(parent)?);

        let terms = spec
            .research
            .as_ref()
            .ok_or_else(|| Error::Invalid("missing research policy".into()))?
            .terms();

        let identity = (
            terms.request_domain,
            context.run_id,
            context.plan_id,
            context.deadline_ms,
            context.parent_attempt_id,
            &parent_observation_sha256,
            &id,
            owner,
            started_unix_ms,
            &request,
        );

        let charge = request
            .history
            .as_ref()
            .and_then(|h| h.limits)
            .map(|limits| limits.charge(request.stage()))
            .transpose()?;

        let request_id = if let Some(charge) = &charge {
            digest(&serde_json::to_vec(&(
                identity,
                context.previous_response_id,
                charge,
            ))?)
        } else if spec.challenges() {
            digest(&serde_json::to_vec(&(
                identity,
                context.previous_response_id,
            ))?)
        } else {
            digest(&serde_json::to_vec(&identity)?)
        };

        Ok(Self {
            id,
            owner: owner.into(),
            started_unix_ms,
            parent_attempt_id: spec.challenges().then(|| context.parent_attempt_id.into()),
            previous_response_id: context.previous_response_id.map(str::to_owned),
            charge,
            billed_cost: (spec.challenges() || spec.format().version == super::PORTABLE)
                .then(|| "unknown".into()),
            parent_observation_sha256,
            request,
            request_id,
            completion: None,
        })
    }

    pub fn describe(&self) -> String {
        let mut text = format!(
            "Research     attempt {} (owner {})\nRequest      {}",
            self.id, self.owner, self.request_id
        );

        let role = if self.request.stage() == Stage::Direct {
            "Director"
        } else {
            "Worker"
        };

        if let Some(history) = &self.request.history {
            text.push_str(&format!(
                "\nTurn         {} ({} ms remaining at handoff)",
                history.stage.name(),
                self.request.remaining_ms
            ));

            if let Some((charge, limits)) = self.charge.as_ref().zip(history.limits) {
                text.push_str(&format!(
                    "\nCharge       {} attempt {}\nBefore turn  {} worker and {} director attempts left, {}\nParent       {}",
                    charge.role, charge.attempt, limits.remaining_worker_attempts,
                    limits.remaining_director_attempts, super::count(self.request.remaining_probes, "probe"), history.parent,
                ));

                if let Some(menu) = &history.menu {
                    let offered = menu
                        .available_actions
                        .iter()
                        .map(|a| a.label())
                        .collect::<Vec<_>>();
                    text.push_str(&format!("\nOffered      {}", offered.join(" or ")));
                }
            }

            if self.completion.is_none() {
                text.push_str(&format!(
                    "\n{role:12} intent outstanding, usage and billed cost unknown"
                ));
            }
        }

        if let Some(done) = &self.completion {
            text.push_str(&format!(
                "\nReply        {}\n{role:12} {} ({} ms, {})\nModel        {} observed, usage {}, billed cost unknown",
                done.response_id, done.disposition.for_stage(self.request.stage()), done.elapsed_ms, done.status,
                done.observation.observed_model.as_deref().unwrap_or("unknown"),
                worker::Usage::describe(done.observation.usage),
            ));

            if let Some(delivery) = done.delivery {
                text.push_str(&delivery.audit(&done.observation));
            }
        }

        text
    }

    pub(in crate::experiment::investigation) fn verify(
        &self,
        context: Context<'_>,
        spec: &Spec,
        contract: &Contract,
        finding: &Finding,
    ) -> Result<Option<Reply>, Error> {
        let rebuilt = Self::new(
            context,
            spec,
            contract,
            finding,
            self.id.clone(),
            &self.owner,
            self.started_unix_ms,
        )?;

        if !valid_attempt_id(&self.id)
            || self.owner.is_empty()
            || self.owner.len() > 96
            || !self
                .owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || self.parent_attempt_id != rebuilt.parent_attempt_id
            || self.previous_response_id != rebuilt.previous_response_id
            || self.charge != rebuilt.charge
            || self.billed_cost != rebuilt.billed_cost
            || self.request != rebuilt.request
            || self.parent_observation_sha256 != rebuilt.parent_observation_sha256
            || self.request_id != rebuilt.request_id
        {
            return Err(Error::Invalid(
                "inconsistent research request or parent".into(),
            ));
        }

        let Some(done) = &self.completion else {
            return Ok(None);
        };
        done.verify(self, spec, context.deadline_ms)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Completion {
    pub elapsed_ms: u64,
    pub finished_unix_ms: u64,
    #[serde(
        default,
        deserialize_with = "Delivery::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub delivery: Option<Delivery>,
    pub status: Status,
    pub observation: worker::Observation,
    pub disposition: Disposition,
    pub response_id: String,
}

impl Completion {
    pub fn new(
        attempt: &Attempt,
        elapsed_ms: u64,
        finished_unix_ms: u64,
        delivery: Option<Delivery>,
        status: Status,
        observation: worker::Observation,
        disposition: Disposition,
    ) -> Result<Self, Error> {
        let mut result = Self {
            elapsed_ms,
            finished_unix_ms,
            delivery,
            status,
            observation,
            disposition,
            response_id: String::new(),
        };
        result.response_id = result.identity(&attempt.request_id)?;
        Ok(result)
    }

    fn verify(
        &self,
        attempt: &Attempt,
        spec: &Spec,
        deadline_ms: u64,
    ) -> Result<Option<Reply>, Error> {
        let runtime = &spec.research.as_ref().ok_or_else(inconsistent)?.runtime;
        let model = runtime.live().ok_or_else(inconsistent)?.model;

        if self.response_id != self.identity(&attempt.request_id)?
            || self.finished_unix_ms < attempt.started_unix_ms
            || !Delivery::valid(
                self.delivery,
                runtime,
                &self.status,
                &self.observation,
                match self.disposition {
                    Disposition::Failed(cause) => Some(cause),
                    _ => None,
                },
                matches!(
                    self.disposition,
                    Disposition::Cancelled | Disposition::Expired
                ),
            )
            || matches!(&self.status, Status::Io(text) if text != "worker I/O failed")
        {
            return Err(inconsistent());
        }

        let expired = self.finished_unix_ms >= deadline_ms
            || self.elapsed_ms >= deadline_ms - attempt.started_unix_ms
            || self.status == Status::Timeout;
        let different = self
            .observation
            .observed_model
            .as_deref()
            .is_some_and(|m| m != model);

        match &self.disposition {
            Disposition::Cancelled => Ok(None),
            _ if self.status == Status::Cancelled => Err(inconsistent()),
            Disposition::Expired if expired => Ok(None),
            _ if expired => Err(inconsistent()),
            Disposition::Failed(reason)
                if reason.consistent(&self.status, &self.observation, different) =>
            {
                Ok(None)
            }
            _ if self.status != Status::Exit(0) || different => Err(inconsistent()),
            Disposition::Invalid {
                problem,
                bytes,
                sha256,
            } if *bytes <= LIMIT
                && problem.possible(attempt.request.stage())
                && (*bytes > attempt.request.max_reply_bytes)
                    == (*problem == Invalid::Oversized)
                && sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
            {
                Ok(None)
            }
            Disposition::Accepted { answer } => Reply::read(answer, &attempt.request)
                .map(Some)
                .map_err(|_| inconsistent()),
            _ => Err(inconsistent()),
        }
    }

    fn identity(&self, request_id: &str) -> Result<String, Error> {
        let identity = (
            "tho.research.response.v1",
            request_id,
            self.elapsed_ms,
            self.finished_unix_ms,
            &self.status,
            &self.observation,
            &self.disposition,
        );

        let bytes = match self.delivery {
            None => serde_json::to_vec(&identity)?,
            Some(delivery) => serde_json::to_vec(&(identity, delivery))?,
        };

        Ok(digest(&bytes))
    }
}

fn inconsistent() -> Error {
    Error::Invalid("inconsistent research attempt or response".into())
}
