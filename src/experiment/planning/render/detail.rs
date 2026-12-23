//! The long form of one request: every recorded call, then the agent's
//! own words under labels that keep them apart from observations.

use super::field;
use crate::experiment::{
    planning::{
        contract::{Proposal, Validation},
        record::{Completion, Record},
    },
    worker::Usage,
};

impl<V> Completion<V> {
    pub(in crate::experiment::planning) fn provider_details(&self, lines: &mut Vec<String>) {
        match self.preflight_confirmed {
            Some(true) => lines.push("  Private login check confirmed.".into()),
            Some(false) => lines.push("  Private login check unconfirmed. No prompt sent.".into()),
            None => {}
        }

        if let Some(estimate) = &self.observation.estimated_cost_usd {
            lines.push(format!(
                "  Provider estimate USD {estimate} · billed cost unknown"
            ));
        }
    }
}

pub(super) fn calls(record: &Record, lines: &mut Vec<String>) {
    lines.push(format!(
        "Recorded attempts · {} · billed cost unknown",
        record.attempts.len()
    ));

    for (index, attempt) in record.attempts.iter().enumerate() {
        lines.push(format!(
            "Call {} · {:?} · stdin SHA-256 {}",
            index + 1,
            attempt.request.role,
            attempt.stdin_sha256
        ));

        if let Some(done) = &attempt.completion {
            let obs = &done.observation;
            lines.push(format!(
                "  {} · {} ms · observed model {} · {}",
                done.status,
                done.elapsed_ms,
                obs.observed_model.as_deref().unwrap_or("unknown"),
                Usage::describe(obs.usage)
            ));

            done.provider_details(lines);

            if let Err(reason) = done.message {
                lines.push(format!("  {reason}"));
            } else if let Validation::Selected(ids) = &done.validation {
                lines.push(format!("  Selected [{}]", ids.join(", ")));
            }
        } else {
            lines.push("  Settlement, usage and observed model unknown.".into());
        }
    }
}

pub(in crate::experiment::planning) fn proposal(p: &Proposal, lines: &mut Vec<String>) {
    for (label, text) in [
        ("Decision", &p.decision),
        ("Constraints", &p.constraints),
        (
            "User statements as understood by the agent",
            &p.user_statements,
        ),
        ("First test", &p.first_test),
        ("Rationale", &p.rationale),
    ] {
        lines.push(field(label, text));
    }

    for observation in &p.observations {
        let o = &observation.0;
        lines.push(field(
            &format!(
                "Agent observation · {} lines {}–{}",
                o.source_id, o.first, o.last
            ),
            &o.claim,
        ));
        lines.push(field("Quoted text", &o.quote));
    }

    for (index, explanation) in p.hypotheses.iter().enumerate() {
        lines.push(field(&format!("Hypothesis {}", index + 1), explanation));
    }

    for (index, comparison) in p.comparisons.iter().enumerate() {
        let c = &comparison.0;
        lines.push(format!("Comparison {}", index + 1));

        for (label, text) in [
            ("Vary", &c.vary),
            ("Hold fixed", &c.hold_fixed),
            ("Measure", &c.measure),
            ("Correctness", &c.correctness),
        ] {
            lines.push(field(label, text));
        }

        for (n, prediction) in c.predictions.iter().enumerate() {
            lines.push(field(&format!("Favors hypothesis {}", n + 1), prediction));
        }
    }

    for (label, text) in [
        ("Stop or reconsider", &p.stop),
        ("Unknowns", &p.unknowns),
        ("Reuse", &p.reuse),
        ("Evaluator work", &p.evaluator_work),
        ("Resource estimate", &p.resources),
        ("Assumptions", &p.assumptions),
        ("Permissions still needed", &p.permissions),
        ("Suggested thresholds", &p.suggested_thresholds),
    ] {
        lines.push(field(label, text));
    }
}
