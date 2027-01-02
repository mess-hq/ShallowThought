//! Both the terminal and the JSON client consume a finding derived only
//! after replay. A verified chain alone cannot justify a recommendation.

use super::*;
use crate::experiment::{
    investigation::paired,
    questions::{self, Problem, Step},
};
use serde_json::{Value, json};

pub(super) struct Finding {
    outcome: &'static str,
    recommendation: Option<&'static str>,
    cap_us: Option<u8>,
    stop_reason: &'static str,
    pub reason: String,
}

impl Finding {
    pub(super) fn from_replay(run: &Run, analysis: &Analysis) -> Result<Self> {
        if !analysis.complete(run) {
            return Ok(Self {
                outcome: "unavailable",
                recommendation: None,
                cap_us: None,
                stop_reason: stopped(run, analysis),
                reason: "No complete result. Preserve partial and late evidence.".into(),
            });
        }

        let (outcome, advice, cap_us, stop_reason, reason) = match &run.grant.terms.setup {
            Plan::Profile(_) => (
                "hold",
                "keep_baseline",
                None,
                "tuning_blocked",
                "HOLD · keep the baseline. One pair per workload cannot justify tuning.".into(),
            ),
            Plan::Poll(_) => match analysis.poll.decision().ok_or(Failure::Missing)? {
                poll::Decision::Confirm(cap) => (
                    "confirmation_required",
                    "confirm_independently",
                    Some(cap),
                    "passing_block",
                    format!("Pass · independently confirm {cap} µs before any adoption."),
                ),
                poll::Decision::Reject => (
                    "rejected",
                    "keep_baseline",
                    None,
                    "two_misses",
                    "Two misses · keep stock 50 µs for now.".into(),
                ),
                poll::Decision::Hold => (
                    "hold",
                    "keep_baseline",
                    None,
                    "inconclusive_block",
                    "HOLD · inconclusive block. No prediction tested by this block.".into(),
                ),
            },
        };

        Ok(Self {
            outcome,
            recommendation: Some(advice),
            cap_us,
            stop_reason,
            reason,
        })
    }
}

impl Review {
    pub(in crate::experiment) fn verified_result(
        &self,
        db: &Connection,
        pin: &str,
    ) -> std::result::Result<String, Error> {
        let history = History::read(db).map_err(|e| invalid(&refusal(e)))?;
        let mut runs = history.runs(self.id()).peekable();

        if runs.peek().is_none() {
            return Err(Problem::refusal(
                "evidence_not_found",
                "journal",
                "No saved comparison for this proposal. Check the original ID and home.",
            ));
        }

        let Some((run, _)) = runs.find(|(_, sha)| *sha == pin) else {
            return Err(Problem::refusal(
                "pin_mismatch",
                "journal",
                "No comparison matches this proposal and digest. Preserve the journal.",
            ));
        };

        if run.held() {
            return Err(Problem::refusal(
                "evidence_unsettled",
                "status",
                "This comparison has no final digest. Do not retry.",
            ));
        }

        run.result(pin, !history.current(run.tested()))
    }
}

impl Run {
    pub(super) fn limitations(&self) -> &'static [&'static str] {
        match self.grant.terms.setup {
            Plan::Profile(_) => &[
                "One pair per workload only.",
                "Collector attestations remain assumptions.",
                "Kernel attribution and generalization remain open.",
            ],
            Plan::Poll(_) => &[
                "One warm tree on one host.",
                "Repeatability, other workloads and the wider CPU gap remain open.",
            ],
        }
    }

    fn result(&self, pin: &str, historical: bool) -> std::result::Result<String, Error> {
        let analysis = self.replay().map_err(|e| invalid(&refusal(e)))?;
        let finding = Finding::from_replay(self, &analysis).map_err(|e| invalid(&refusal(e)))?;
        let basis = &self.tested().basis;
        let execution = self.settlement().map_err(|e| invalid(&refusal(e)))?;
        let progress = self.activity().map_err(|e| invalid(&refusal(e)))?;

        let phase = match execution {
            Settlement::Completed => "completed",
            Settlement::Cancelled => "cancelled",
            Settlement::Failed => "failed",
            _ => "stopped",
        };

        Step::new(
            phase,
            finding.stop_reason,
            questions::Action::Inspect("evidence"),
        )
        .render(
            "result",
            json!({
                "request_id": basis.source.proposal, "draft_id": basis.source.draft,
                "revision": basis.source.draft_revision, "plan_revision": basis.revision,
                "plan_sha256": basis.plan_sha256, "decision_id": basis.decision,
                "preparation_id": self.tested().preparation,
                "qualification_id": self.tested().qualification,
                "qualification_sha256": self.tested().qualification_sha256,
                "evaluator_review_sha256": self.grant.terms.reviewed,
                "experiment_id": self.id(), "job_id": self.id(),
                "grant_sha256": self.grant.sha256, "evidence_sha256": pin,
                "historical": historical, "synthetic": self.grant.synthetic(),
                "execution": execution, "verification": "verified",
                "outcome": finding.outcome, "publication": "not_published",
                "recommendation": finding.recommendation, "candidate_poll_us": finding.cap_us,
                "stop_reason": finding.stop_reason, "reason": finding.reason,
                "late_receipt": analysis.late, "observation_failure": analysis.failure,
                "limitations": self.limitations(), "progress": progress,
                "agent_interpretation": null, "evidence": self.facts(&analysis),
            }),
            true,
        )
    }

    fn facts(&self, analysis: &Analysis) -> Value {
        if !analysis.complete(self) {
            return Value::Null;
        }

        let terms = &self.grant.terms;

        match &terms.setup {
            Plan::Profile(setup) => json!({
                "contract": terms.purpose,
                "baseline": {"tool": "sweep", "revision": setup.sweep_revision},
                "comparator": {"tool": "gdu", "revision": setup.gdu_revision},
                "difference": "sweep_minus_gdu",
                "pairs_per_workload": 1,
                "thresholds": {
                    "equal_allocated_bytes": true, "max_mixed_frames": 0,
                    "min_relevant_frames": u32::from(terms.purpose != "user-space-pairs-v1"),
                    "sample_limit_per_scan": setup.samples_per_scan,
                    "scan_limit_ms": setup.scan_ms,
                },
                "observations": analysis.observations.rows(),
                "evaluator_judgments": analysis.answers,
            }),
            Plan::Poll(setup) => json!({
                "contract": terms.purpose,
                "baseline": {"tool": "sweep", "revision": setup.sweep_revision, "poll_us": 50},
                "thresholds": {
                    "min_cpu_saved_us": paired::MIN_SAVED_US,
                    "max_wall_ratio": {"numerator": paired::MAX_WALL_RATIO.0, "denominator": paired::MAX_WALL_RATIO.1},
                    "min_agreeing_pairs": paired::MIN_AGREEMENT,
                    "both_order_medians_agree": true,
                },
                "blocks": analysis.poll.blocks(),
            }),
        }
    }
}

fn stopped(run: &Run, analysis: &Analysis) -> &'static str {
    match run.stop {
        Some(Stop::Cancelled) => "cancelled",
        Some(Stop::Expired) => "deadline_expired",
        Some(Stop::Retired) => "authority_retired",
        Some(Stop::InstallationChanged) => "installation_changed",
        Some(Stop::CollectorUnavailable) => "collector_unavailable",
        Some(Stop::InsufficientBudget) => "insufficient_budget",
        Some(Stop::OwnerLost) => "owner_lost",
        None if analysis.late => "late_receipt",
        None if analysis.failure.is_some() => "observation_failed",
        None => "incomplete",
    }
}
