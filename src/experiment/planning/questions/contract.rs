//! Public research JSON is a projection of an observation or a decision.
//! No command string, provider text or identifier is an action capability.

use serde::Serialize;
use serde_json::{Value, json};

use super::Error;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Wait,
    Inspect(&'static str),
    Decide(&'static str),
    Reconcile(&'static str),
    Preview,
    Verify,
}

impl Action {
    fn fields(self) -> Value {
        let (kind, actor, target) = match self {
            Self::Wait => ("wait", "caller", "status"),
            Self::Inspect(view) => ("inspect", "caller", view),
            Self::Decide(decision) => ("human_decision", "human", decision),
            Self::Reconcile(view) => ("reconcile", "human", view),
            Self::Preview => ("preview", "caller", "experiment"),
            Self::Verify => ("verify", "caller", "evidence"),
        };

        json!({"kind":kind, "actor":actor, "target":target})
    }
}

#[derive(Debug)]
pub(crate) struct Step {
    pub phase: &'static str,
    pub code: &'static str,
    pub action: Action,
    pub(super) blocking_draft_id: Option<String>,
}

impl Step {
    pub(crate) fn new(phase: &'static str, code: &'static str, action: Action) -> Self {
        Self {
            phase,
            code,
            action,
            blocking_draft_id: None,
        }
    }

    pub(crate) fn awaiting_approval(code: &'static str, decision: &'static str) -> Self {
        Self::new("awaiting_approval", code, Action::Decide(decision))
    }

    pub(crate) fn render(
        &self,
        kind: &'static str,
        fields: Value,
        json: bool,
    ) -> Result<String, Error> {
        let response = Response {
            schema_version: 1,
            kind,
            phase: self.phase,
            reason_code: self.code,
            action: self.action.fields(),
            blocking_draft_id: self.blocking_draft_id.as_deref(),
            fields,
        };

        if json {
            Ok(serde_json::to_string(&response)?)
        } else {
            Ok(crate::experiment::escape::displayed(
                &serde_json::to_string_pretty(&response)?,
            ))
        }
    }
}

#[derive(Serialize)]
struct Response<'a> {
    schema_version: u32,
    kind: &'static str,
    phase: &'static str,
    reason_code: &'static str,
    action: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocking_draft_id: Option<&'a str>,
    #[serde(flatten)]
    fields: Value,
}

/// An expected refusal with a public explanation. Other errors, including
/// arbitrary owner and database diagnostics, never cross this boundary.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Problem {
    pub(crate) step: Step,
    message: String,
}

impl Problem {
    pub(in crate::experiment) fn refusal(
        code: &'static str,
        target: &'static str,
        message: &'static str,
    ) -> Error {
        Self::report(Step::new("failed", code, Action::Inspect(target)), message)
    }

    pub(super) fn missing() -> Error {
        Self::refusal(
            "request_not_found",
            "home",
            "No such request in this private home. Check the original ID and home. Do not retry.",
        )
    }

    pub(super) fn report(step: Step, message: impl Into<String>) -> Error {
        Self {
            step,
            message: message.into(),
        }
        .into()
    }
}
