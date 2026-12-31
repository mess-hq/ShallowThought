//! A research worker can make claims about public inputs. The owner keeps
//! the reference outputs, code, run identity and all execution authority.

mod attempt;
mod delivery;
mod director;
mod format;
mod proposal;
mod reply;
mod request;

pub(in crate::experiment) use attempt::{Attempt, Completion, Context};
pub(in crate::experiment) use delivery::Delivery;
pub(super) use director::{Action, Direction, Menu};
pub(in crate::experiment) use format::{ADAPTIVE, Format, PORTABLE};
pub(in crate::experiment) use proposal::Proposal;
pub(super) use reply::Reply;
pub(in crate::experiment) use reply::{Disposition, FailureKind};
pub(super) use request::difference;
pub(in crate::experiment) use request::{Request, Stage};

use serde::{Deserialize, Serialize};

use super::{COUNT_LIMIT, Error, SAMPLE_LIMIT, TEXT_LIMIT, count, synthesis};
use crate::experiment::{
    bundle::{FILE_LIMIT, digest},
    definition::DEFINITION_LIMIT,
    evaluate::{Evaluation, Step},
    process::LIMIT,
    worker::{self, Runtime},
};

pub(in crate::experiment) const MAX_TURNS: usize = Evaluation::PROBES.len() - 1;
const MAX_REPLY: usize = 32 * 1024;
const MAX_REQUEST: usize = 128 * 1024;
const MAX_PROSE: usize = 1024;

// Bundle::seal falls back to compact JSON. Include the entire campaign
// twice for string escaping (including the private submission claim), and
// the question again in the finding. A turn retains its request, a doubly
// escaped valid JSON reply and the parsed proposal. The first selection's
// row map fits inside one proposal. Challenge and Reopen test only two
// predictions each. Each selection also stores its input. Observations
// have four arrays (input, reference, candidate, after).
const _: () = {
    let array = 4 * SAMPLE_LIMIT + 1; // [255,...,255]
    let text = 2 * (DEFINITION_LIMIT + TEXT_LIMIT);
    let turns = MAX_TURNS * (MAX_REQUEST + 3 * MAX_REPLY);
    let selections = MAX_REPLY + (MAX_TURNS + 2 * (MAX_TURNS - 1)) * array;
    let observations = (MAX_TURNS + 1) * 4 * array;
    // Plan, fixed fields, scores and names (16 inputs, at most 19 claims),
    // 9 local and 3 research attempt headers, counters and digests.
    let metadata = 64 * 1024;
    let research = text + turns + selections + observations + metadata;
    // Leave one byte for the trailing newline.
    assert!(research + synthesis::RECORD_ALLOWANCE < FILE_LIMIT);
};
const DISCLOSURE: &str = "question, public requirements and framing, first probe ID, input, expected, actual and after bytes, unused probe IDs and inputs, remaining limits, instructions and response schema";

const CHALLENGE_DISCLOSURE: &str = "question, public requirements and framing, verified observations including matches, unused probe IDs and inputs, surviving claim and predictions, eliminated IDs with contradiction witnesses, remaining limits, instructions and response schema";
const CONDITIONS: &str = "Propose after a verified mismatch with unchanged input. Challenge only a sole survivor of the first follow-up. Stop if it survives. If contradicted, reopen once with one rival or two new explanations if both failed. Each fresh worker may abstain. Test only a separating unused input. Stop after the reopened test or when inputs run out.";

const SINGLE: Terms = Terms {
    steps: &Step::INVESTIGATION,
    request_domain: "tho.research.request.v1",
    instructions: request::INSTRUCTIONS,
    schema: proposal::SCHEMA,
    wire_version: 1,
    disclosure: DISCLOSURE,
    max_attempts: 1,
    max_probes: 2,
    max_request: MAX_REQUEST,
};

const CHALLENGE: Terms = Terms {
    steps: &Step::CHALLENGE,
    request_domain: "tho.research.request.v2",
    instructions: request::CHALLENGE_INSTRUCTIONS,
    schema: proposal::CHALLENGE_SCHEMA,
    wire_version: 2,
    disclosure: CHALLENGE_DISCLOSURE,
    max_attempts: MAX_TURNS,
    max_probes: MAX_TURNS + 1,
    max_request: MAX_REQUEST,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    ChallengeV1,
    AdaptiveV1,
}

// The formats and ceilings one policy fixes. Every site that picks a
// format reads them here, so a new policy has to state each of them.
pub(in crate::experiment) struct Terms {
    pub steps: &'static [Step],
    pub request_domain: &'static str,
    pub instructions: &'static str,
    pub schema: &'static str,
    wire_version: u32,
    disclosure: &'static str,
    max_attempts: usize,
    max_probes: usize,
    max_request: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Public {
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    synthesis: Option<synthesis::Mode>,
    pub(super) requirements: String,
    pub(super) framing: String,
}

impl Public {
    // Exhaustive on purpose. A second mode cannot inherit these by default.
    fn terms(&self) -> &'static Terms {
        match self.policy {
            None => &SINGLE,
            Some(Mode::ChallengeV1) => &CHALLENGE,
            Some(Mode::AdaptiveV1) => &director::ADAPTIVE,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Policy {
    pub public: Public,
    pub runtime: Runtime,
    disclosure: String,
    request_version: u32,
    response_version: u32,
    instructions_sha256: String,
    schema_sha256: String,
    max_attempts: usize,
    max_probes: usize,
    max_request_bytes: usize,
    max_reply_bytes: usize,
    max_explanations: usize,
    max_prediction_bytes: usize,
    max_prose_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synthesis: Option<synthesis::Terms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    director: Option<director::Terms>,
}

impl Policy {
    pub(super) fn resolve(public: Public, runtime: Option<&Runtime>) -> Result<Self, Error> {
        let Some(runtime) = runtime.filter(|r| r.research().is_some()) else {
            return Err(Error::Invalid(
                "research requires an eligible Codex or Claude Code environment. Configure environment.toml in ~/.tho (or THO_HOME) or use --environment FILE".into(),
            ));
        };

        if public.synthesis.is_some() && public.policy != Some(Mode::ChallengeV1) {
            return Err(Error::Invalid("brief-v1 requires challenge-v1".into()));
        }

        let terms = public.terms();
        let format = Format::new(&public, runtime.research());
        let synthesis = public
            .synthesis
            .map(|mode| synthesis::Terms::new(mode, format.version));

        Ok(Self {
            director: format.adaptive().then(director::Terms::new),
            public,
            runtime: runtime.clone(),
            disclosure: terms.disclosure.into(),
            request_version: terms.wire_version,
            response_version: terms.wire_version,
            instructions_sha256: digest(terms.instructions.as_bytes()),
            schema_sha256: digest(terms.schema.as_bytes()),
            max_attempts: terms.max_attempts,
            max_probes: terms.max_probes,
            max_request_bytes: terms.max_request,
            max_reply_bytes: MAX_REPLY,
            max_explanations: COUNT_LIMIT,
            max_prediction_bytes: SAMPLE_LIMIT,
            max_prose_bytes: MAX_PROSE,
            synthesis,
        })
    }

    pub fn terms(&self) -> &'static Terms {
        self.public.terms()
    }

    pub fn adaptive(&self) -> bool {
        self.public.policy == Some(Mode::AdaptiveV1)
    }

    pub fn requires_binding(&self) -> bool {
        self.adaptive()
            || self
                .runtime
                .policy()
                .and_then(worker::Policy::check)
                .is_some()
    }

    // Whether the owner keeps a chain of turns and decisions.
    pub fn challenges(&self) -> bool {
        Format::for_policy(Some(self)).challenges()
    }

    pub(super) fn validate(&self, question: &str) -> Result<(), Error> {
        let public = &self.public;

        if ![question, &public.requirements, &public.framing]
            .iter()
            .all(|text| {
                !text.trim().is_empty() && text.len() <= TEXT_LIMIT && worker::reviewable(text)
            })
        {
            return Err(Error::Invalid(
                "public question, requirements and framing each need 1–4096 visible UTF-8 bytes"
                    .into(),
            ));
        }

        if *self != Self::resolve(public.clone(), Some(&self.runtime))? {
            return Err(Error::Invalid("unsupported research controls".into()));
        }

        Ok(())
    }

    pub fn grant(&self) -> String {
        format!("--allow-provider {}", self.runtime.name())
    }

    fn calls(&self) -> (usize, usize) {
        let calls = self.max_attempts + usize::from(self.synthesis.is_some());
        let checks = self
            .runtime
            .policy()
            .and_then(worker::Policy::check)
            .map_or(0, |_| calls);
        (calls, checks)
    }

    pub fn authorization(&self, plan_id: &str) -> serde_json::Value {
        let (calls, checks) = self.calls();
        let live = self.runtime.live();
        let mut summary = serde_json::json!({
            "evaluation": format!("--approve-plan {plan_id}"),
            "research": self.grant(),
            "runtime": self.runtime,
            "record_version": Format::for_policy(Some(self)).version,
            "sends": self.disclosure,
            "controls": live.as_ref().map(|l| l.provider.info().controls),
            "fresh_tool_free_reply": true,
            "max_experiments": self.max_probes,
            "max_worker_attempts": calls,
            "max_research_attempts": self.max_attempts,
            "max_model_calls": calls,
            "max_login_checks": checks,
            "max_request_bytes": self.max_request_bytes,
            "max_reply_bytes": self.max_reply_bytes,
            "max_explanations": self.max_explanations,
            "max_prediction_bytes": self.max_prediction_bytes,
            "max_prose_bytes": self.max_prose_bytes,
            "output_bytes_per_stream": LIMIT,
            "login_requirement": live.as_ref().map(|l| l.provider.info().login),
            "login_check": self.runtime.policy().and_then(worker::Policy::disclosure),
            "login_checked": false, "observed_model": null,
            "follow_up": if self.challenges() { CONDITIONS } else { "only after a verified output mismatch, unchanged input and separating predictions" },
            "provider_retries": "no application retries, internal transport retries possible",
            "cost": "unknown, no billing cap",
            "deadline": "one original deadline including downtime",
        });

        if let Some(terms) = &self.director {
            terms.disclose(&mut summary);
        }

        if let Some(terms) = &self.synthesis {
            summary["synthesis"] = serde_json::json!(terms);
        }

        summary
    }

    pub fn preview(&self) -> Vec<String> {
        let (conditions, attempts, phase) = if let Some(terms) = &self.director {
            (
                format!("adaptive-v1. {}", terms.conditions),
                terms.limits(),
                "initial ",
            )
        } else if self.challenges() {
            (
                format!("challenge-v1. {CONDITIONS}"),
                format!("At most {} sequential turns", self.max_attempts),
                "initial ",
            )
        } else {
            (
                "Only after a verified output mismatch with unchanged input.".into(),
                "One turn".into(),
                "",
            )
        };

        let mut lines = vec![
            format!("Requirements {:?}", self.public.requirements),
            format!("Framing      {:?}", self.public.framing),
            format!("Sends        {}", self.disclosure),
            format!("Research     {conditions}"),
            format!(
                "Limits       {attempts}, {} request bytes, {MAX_REPLY} reply bytes, {LIMIT} bytes per stream",
                self.max_request_bytes
            ),
            format!(
                "Response     v{} abstention or 2–{COUNT_LIMIT} {phase}explanations with citations, prose up to {MAX_PROSE} bytes and exact predictions up to {SAMPLE_LIMIT} bytes each",
                self.response_version
            ),
            format!(
                "Approval     {} with this environment (login unchecked)",
                self.grant()
            ),
        ];

        if let Some(terms) = &self.director {
            lines.push(terms.preview());
            lines.push(format!(
                "Worker       Instructions {}\n             Schema {}",
                self.instructions_sha256, self.schema_sha256
            ));
        }

        let (calls, checks) = self.calls();
        lines.push(format!("Checks       One version check and at most {} distinct probes including the incident. One deadline includes downtime.", self.max_probes));
        lines.push(format!(
            "Provider     At most {} and {}. Evidence v{}.",
            count(calls, "model call"),
            count(checks, "private login check"),
            Format::for_policy(Some(self)).version
        ));
        lines.push("Limits       Internal retries and billed cost unknown. No billing cap or fallback. Separate directories do not guarantee isolation.".into());

        if let Some(live) = self.runtime.live() {
            let info = live.provider.info();
            lines.push(format!(
                "Worker       {}, CLI {} (declared), {}. Fresh, no tools or application retries.",
                self.runtime.description(),
                live.cli_version,
                info.controls
            ));
            lines.push(format!("Login        {} (unchecked)", info.login));

            if let Some(check) = live.policy.and_then(worker::Policy::disclosure) {
                lines.push(format!("Check        {check}"));
            }
        }

        if let Some(terms) = &self.synthesis {
            lines.extend(terms.preview());
        }

        lines
    }
}
