//! Keep CLI.2 labels and display guidance alongside the structured decision.
//! No decision depends on matching display text.

use super::*;
use crate::experiment::planning::record::Stop;

pub(super) struct Status {
    pub state: &'static str,
    pub step: Step,
    pub reason: String,
    pub next: String,
}

impl Status {
    fn new(
        state: &'static str,
        step: Step,
        reason: impl Into<String>,
        next: impl Into<String>,
    ) -> Self {
        Self {
            state,
            step,
            reason: reason.into(),
            next: next.into(),
        }
    }

    pub(super) fn preview() -> Self {
        Self::new(
            "preview",
            Step::new("preview", "not_admitted", Action::Reconcile("status")),
            "No admission recorded. This ID alone grants nothing.",
            "Review the original disclosure and check for any outstanding submitter before deciding.",
        )
    }

    pub(super) fn stale() -> Self {
        Self::new(
            "stale",
            Step::new("stale", "draft_changed", Action::Reconcile("status")),
            "The draft changed.",
            "Check for an outstanding submitter before requesting a fresh preview.",
        )
    }

    pub(super) fn historical(id: &str) -> Self {
        Self::new(
            "historical",
            Step::new("historical", "request_retired", Action::Inspect("request")),
            "This request cannot establish a current design.",
            format!("tho history {id} request"),
        )
    }

    pub(super) fn provider(id: &str, admitted: bool) -> Self {
        let phase = if admitted { "accepted" } else { "active" };
        Self::new(
            "accepted",
            Step::new(phase, "provider_pending", Action::Wait),
            "Planning or review has not settled.",
            format!("tho status {id} --json"),
        )
    }

    pub(super) fn lost_provider(draft: &str) -> Self {
        Self::new(
            "unresolved",
            Step::new(
                "delivery_unknown",
                "provider_unsettled",
                Action::Reconcile("draft"),
            ),
            "Possible disclosure or charge. Do not retry. Only a human can check and account for outstanding calls.",
            format!("tho history {draft}"),
        )
    }

    pub(super) fn qualifying(id: &str, lost: bool) -> Self {
        if lost {
            return Self::new(
                "unresolved",
                Step::new(
                    "delivery_unknown",
                    "qualification_unsettled",
                    Action::Reconcile("checks"),
                ),
                "Qualification effects or cleanup are unresolved. Preserve the journal. Do not retry.",
                format!("tho history {id} checks"),
            );
        }

        Self::new(
            "accepted",
            Step::new("active", "qualification_running", Action::Wait),
            "Evaluator qualification is in progress. Wait for settlement.",
            format!("tho status {id} --json"),
        )
    }

    pub(super) fn planning(saved: &History, phase: Phase) -> Self {
        let id = &saved.record.inputs.id;
        let inspect = format!("tho history {id} request");
        let method = format!("tho history {id} method");

        match phase {
            Phase::Admitted
            | Phase::Planning
            | Phase::PlanSaved
            | Phase::Reviewing
            | Phase::Cancelling => Self::provider(id, phase == Phase::Admitted),
            Phase::Clarification => Self::new(
                "clarification",
                Step::new(
                    "awaiting_clarification",
                    "clarification_required",
                    Action::Decide("clarification"),
                ),
                "Read the clarification and resolve it before further work.",
                saved.review.as_ref().map_or(inspect, |_| method),
            ),
            Phase::ChangesNeeded => Self::new(
                "review_required",
                Step::new(
                    "awaiting_approval",
                    "revision_required",
                    Action::Decide("revision"),
                ),
                "The design needs revision and a valid methodology review.",
                method,
            ),
            Phase::ReviewMissing | Phase::Supported => {
                let stop = saved.review.as_ref().and_then(Review::missing_method);
                let (phase, code) = stopped(stop, "review_missing");
                Self::new(
                    "review_required",
                    Step::new(phase, code, Action::Inspect("method")),
                    "Cannot confirm a current review. Inspect the record before further work.",
                    method,
                )
            }
            Phase::Uncertain | Phase::Unconfirmed => Self::lost_provider(saved.draft()),
            Phase::Refused | Phase::Stopped => {
                let (phase, code) = stopped(saved.stop(), "planning_failed");
                Self::new(
                    "stopped",
                    Step::new(phase, code, Action::Inspect("request")),
                    "Planning stopped. Inspect the recorded attempts and charges.",
                    inspect,
                )
            }
        }
    }

    pub(super) fn readiness(id: &str, readiness: Readiness, q: Option<&Qualification>) -> Self {
        match readiness {
            Readiness::Unsupported => Self::new(
                "unsupported",
                Step::new("unsupported", "unsupported_plan", Action::Inspect("plan")),
                "No reviewed experiment matches this exact design. Do not substitute another plan.",
                format!("tho history {id} plan"),
            ),
            Readiness::Approval => Self::new(
                "design_approval_required",
                Step::new(
                    "awaiting_approval",
                    "design_approval_required",
                    Action::Decide("design"),
                ),
                "A human must accept the current reviewed design in a compatible client.",
                format!("tho history {id} review"),
            ),
            Readiness::Preparation => Self::new(
                "evaluator_unavailable",
                Step::new(
                    "awaiting_approval",
                    "preparation_required",
                    Action::Decide("preparation"),
                ),
                "An evaluator must be prepared for this design under a separate grant.",
                format!("tho history {id} review"),
            ),
            Readiness::PreparationStopped(stop) => {
                let (phase, code) = stopped(stop, "preparation_failed");
                Self::new(
                    "evaluator_unavailable",
                    Step::new(phase, code, Action::Inspect("preparations")),
                    "No usable evaluator draft was recorded. Inspect the preparation before deciding.",
                    format!("tho history {id} preparations"),
                )
            }
            Readiness::Assignment => Self::new(
                "evaluator_unavailable",
                Step::new(
                    "awaiting_approval",
                    "assignment_required",
                    Action::Decide("assignment"),
                ),
                "A trusted assignment is required for this evaluator.",
                format!("tho history {id} checks"),
            ),
            Readiness::Qualification => Self::new(
                "evaluator_unavailable",
                Step::new(
                    "awaiting_approval",
                    "qualification_required",
                    Action::Decide("qualification"),
                ),
                "A completed isolated qualification is required first.",
                format!("tho history {id} checks"),
            ),
            Readiness::Evaluator(reason) => Self::new(
                "evaluator_unavailable",
                unavailable(q),
                reason,
                format!("tho history {id} checks"),
            ),
            Readiness::HumanReview => Self::new(
                "evaluator_review_required",
                Step::new(
                    "awaiting_approval",
                    "evaluator_review_required",
                    Action::Decide("evaluator"),
                ),
                "A human must review and accept the exact qualified evaluator.",
                format!("tho history {id} source"),
            ),
            Readiness::Busy(Some(holder)) => {
                let mut step = Step::new("stopped", "slot_unavailable", Action::Reconcile("draft"));
                step.blocking_draft_id = Some(holder.draft.clone());
                Self::new(
                    "unresolved",
                    step,
                    holder.message(),
                    format!("tho history {}", holder.draft),
                )
            }
            Readiness::Busy(None) => Self::new(
                "unresolved",
                Step::new("stopped", "slot_unavailable", Action::Reconcile("home")),
                "Cannot confirm a free execution slot. Do not retry.",
                "Inspect outstanding work in the private home.",
            ),
            Readiness::Eligible => Self::new(
                "experiment_grant_required",
                Step::new(
                    "awaiting_approval",
                    "experiment_preview_available",
                    Action::Preview,
                ),
                "Preview on the reviewed installation. Execution requires a separate grant.",
                format!("tho experiment {id} --json"),
            ),
        }
    }

    pub(super) fn recorded(id: &str, last: &Comparison) -> Self {
        let mut next = format!("tho history {id} evidence");

        if let Some(sha) = &last.sha256 {
            next.push_str(&format!(" --sha256 {sha}"));
        }

        let (state, step, reason) = match last.execution {
            Settlement::Unresolved => (
                "unresolved",
                Step::new(
                    "delivery_unknown",
                    "experiment_unsettled",
                    Action::Reconcile("evidence"),
                ),
                "Experiment effects or cleanup are unresolved. Preserve the journal. Do not retry.",
            ),
            Settlement::Running => (
                "experiment_running",
                Step::new("active", "experiment_running", Action::Wait),
                "Experiment admitted. Wait for settlement.",
            ),
            _ if last.historical => (
                "historical",
                Step::new("historical", "comparison_retired", Action::Verify),
                "This evidence belongs to an earlier approval or qualification.",
            ),
            Settlement::Completed => (
                "complete",
                Step::new("completed", "comparison_complete", Action::Verify),
                if last.synthetic {
                    "Simulation complete. No real measurements."
                } else {
                    "Experiment settled. Verify the saved evidence before interpreting it."
                },
            ),
            state => {
                let (phase, code) = match state {
                    Settlement::Cancelled => ("cancelled", "experiment_cancelled"),
                    Settlement::Failed => ("failed", "experiment_failed"),
                    _ => ("stopped", "experiment_stopped"),
                };

                (
                    "stopped",
                    Step::new(phase, code, Action::Verify),
                    "Experiment stopped without a complete result. Inspect the recorded charges.",
                )
            }
        };

        Self::new(state, step, reason, next)
    }
}

fn stopped(stop: Option<Stop>, failure: &'static str) -> (&'static str, &'static str) {
    match stop {
        Some(Stop::Cancelled) => ("cancelled", "provider_cancelled"),
        Some(Stop::Expired) => ("stopped", "deadline_expired"),
        Some(Stop::Interrupted) => ("stopped", "owner_interrupted"),
        Some(Stop::Accounted) => ("stopped", "call_accounted"),
        Some(Stop::Uncertain) => ("delivery_unknown", "provider_unsettled"),
        None => ("failed", failure),
    }
}

fn unavailable(q: Option<&Qualification>) -> Step {
    let (phase, code) = match q.and_then(|q| q.details.as_ref().map(|d| (q.execution, d))) {
        None => ("stopped", "evaluator_unavailable"),
        Some((Settlement::Cancelled, _)) => ("cancelled", "qualification_cancelled"),
        Some((Settlement::Stopped, _)) => ("stopped", "qualification_stopped"),
        Some((_, details)) if details.passed != Some(true) => ("failed", "qualification_failed"),
        Some((_, details)) if details.synthetic => ("unsupported", "synthetic_qualification"),
        Some(_) => ("stopped", "qualification_unavailable"),
    };

    Step::new(phase, code, Action::Inspect("checks"))
}
