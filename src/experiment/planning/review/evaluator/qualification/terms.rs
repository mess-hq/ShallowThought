//! Freeze a qualification from one snapshot. Neither a previous grant nor
//! a screen supplies a single term to the next derivation.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    Association, Basis, Digests, Failure, Obstacle, Result, Review, Selection, Signals, digest,
    events, hash, require, storage,
};
use crate::experiment::{
    controls::{Evidence, Format, Index, Pins},
    execution::STREAM_CAP,
    planning::{Grant, review::slot_free},
    store,
};

const V1: &str = "simulated-qualification-v1";
const V2: &str = "simulated-qualification-v2";
const PURPOSE: &str = "simulated-qualification-v3";

impl Association {
    /// Drop the snapshot before asking for consent. Waiting for the human
    /// still consumes time on the operation's original clock.
    pub(in super::super) fn preview(
        &self,
        db: &mut Connection,
        signals: &Signals,
    ) -> Result<Terms> {
        let tx = db.transaction()?;
        slot_free(&tx)?;
        let id = format!("qualification-{}", store::random_id(&tx)?);
        let previous = storage::previous(&tx, &self.preparation)?;
        let (terms, _) = self.derive(&tx, &id, previous)?;
        require(signals.stopped(&terms).is_none(), "cancelled or expired")?;
        Ok(terms)
    }

    pub(in super::super) fn derive(
        &self,
        db: &Connection,
        id: &str,
        previous: Option<String>,
    ) -> Result<(Terms, String)> {
        let review = events::load(db, &self.proposal)?;
        review.preparations.intact()?;
        let selected = review.qualification(Some(self))?;
        selected.freeze(&review, id, previous)
    }
}

impl Selection<'_> {
    fn freeze(
        &self,
        review: &Review,
        id: &str,
        previous: Option<String>,
    ) -> Result<(Terms, String)> {
        let approved = review.handoff().map_err(|_| Failure::Refused("approval"))?;
        let basis = Basis::of(&approved);
        let record = self.record;
        let plan = &approved.revision.plan;
        let source = record
            .evaluator(review)
            .ok_or(Failure::Refused("draft"))?
            .source;
        let host = self.host;
        let assigned = &self.verified.entry;
        let pins = &self.policy.pins;
        let mut ordinal = 0;
        let mut evidence = Evidence::freeze(
            assigned.suite.clone(),
            basis.revision as u64,
            assigned.identity.format.clone(),
            pins.clone(),
            [(self.program, source.as_str())],
            |_| {
                ordinal += 1;
                format!("{id}-{ordinal}")
            },
        )?;

        if host.reverse {
            evidence = evidence.reverse_trials()?;
        }

        let manifest = evidence.frozen(pins, &source)?;
        let (rule, index) = evidence.assignment();
        let checks = &assigned.checks;
        self.verify_mapping(rule, index)?;
        require(ordinal == 1 + self.cases, "budget")?;
        let terms = Terms {
            purpose: PURPOSE.into(),
            assignment_id: Some(self.verified.id.clone()),
            id: id.into(),
            previous,
            basis,
            preparation: record.inputs.id.clone(),
            number: record.inputs.number,
            request_sha256: record.inputs.stdin_sha256.clone(),
            schema_sha256: record.inputs.schema_sha256.clone(),
            author_grant: record.grant.clone(),
            draft: self.draft.clone(),
            constraints: plan.constraints.clone(),
            permissions: plan.permissions.clone(),
            plan_content_sha256: hash(plan)?,
            contract_sha256: assigned.identity.contract_sha256.clone(),
            guide_sha256: assigned.identity.guide_sha256.clone(),
            format: assigned.identity.format.clone(),
            suite_sha256: checks.suite_sha256.clone(),
            manifest_sha256: digest(manifest.as_bytes()),
            rule: rule.into(),
            assignment: index.clone(),
            target: self.policy.target.into(),
            budget: Budget {
                builds: 1,
                trials: self.cases,
                stdout: Some(self.stdout.clone()),
                model_calls: 0,
                project_operations: 0,
                deadline_ms: self.policy.deadline_ms,
                retries: 0,
            },
        };
        require(terms.matches(record, &source), "different preparation")?;
        Ok((terms, manifest))
    }

    // Dispatch order and attempt IDs are independent of the reviewed mapping.
    fn verify_mapping(&self, rule: &str, index: &Index) -> Result<()> {
        let checks = &self.verified.entry.checks;
        let [program] = index.programs.as_slice() else {
            return Err(Failure::Refused("one program required"));
        };
        let mapping = program
            .runs
            .iter()
            .map(|trial| {
                (
                    trial.case.clone(),
                    (trial.input_sha256.clone(), trial.expected_sha256.clone()),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        require(
            rule == checks.rule && mapping == checks.cases,
            "different assigned checks",
        )
    }
}

/// The pinned allowance stays in the assignment. Only the smaller of the
/// run allowance and the record reader's ceiling is available to each trial.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Stdout {
    pub rule: String,
    pub required: u64,
    pub effective: u64,
    pub maximum: u64,
}

impl Stdout {
    pub(in super::super) fn fit(
        required: Option<u64>,
        pins: &Pins,
        trials: usize,
    ) -> std::result::Result<Self, Obstacle> {
        let required = required.ok_or(Obstacle::Sizing)?;
        let effective = pins.run.stdout_bytes.get().min(STREAM_CAP);

        if effective < required {
            return Err(Obstacle::Output {
                required,
                effective,
                shortfall: required - effective,
            });
        }

        let trials = u64::try_from(trials).map_err(|_| Obstacle::Sizing)?;
        Ok(Self {
            rule: "compact-json-lf-v1".into(),
            required,
            effective,
            maximum: effective.checked_mul(trials).ok_or(Obstacle::Sizing)?,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Budget {
    pub builds: usize,
    pub trials: usize,
    // Spent v1 and v2 grants have no sizing terms. Preserve their hashes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<Stdout>,
    pub model_calls: usize,
    pub project_operations: usize,
    /// Absolute on the injected clock. Waiting at the prompt costs time.
    pub deadline_ms: u64,
    pub retries: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Terms {
    pub purpose: String,
    // Omission preserves the exact bytes of spent v1 grants. No fresh
    // preview can issue one, even when its program and plan are unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment_id: Option<String>,
    pub id: String,
    pub previous: Option<String>,
    pub basis: Basis,
    pub preparation: String,
    pub number: i64,
    pub request_sha256: String,
    pub schema_sha256: String,
    pub author_grant: Grant,
    pub draft: Digests,
    pub constraints: String,
    pub permissions: String,
    pub plan_content_sha256: String,
    pub contract_sha256: String,
    pub guide_sha256: String,
    pub format: Format,
    pub suite_sha256: String,
    pub manifest_sha256: String,
    pub rule: String,
    pub assignment: Index,
    pub target: String,
    pub budget: Budget,
}

impl Terms {
    fn supported(&self) -> bool {
        match (
            self.purpose.as_str(),
            &self.assignment_id,
            &self.budget.stdout,
        ) {
            (V1, None, None) => true,
            (V2, Some(id), None) | (PURPOSE, Some(id), Some(_)) => id
                .strip_prefix("assignment-")
                .is_some_and(|sha| crate::experiment::planning::hex(sha, 64)),
            _ => false,
        }
    }

    pub(super) fn covers(&self, evidence: &Evidence) -> Result<bool> {
        let (revision, suite, format) = evidence.context();
        let (rule, index) = evidence.assignment();
        let [program] = index.programs.as_slice() else {
            return Ok(false);
        };
        let budget = &self.budget;
        Ok(self.supported()
            && !self.target.is_empty()
            && self.basis.revision as u64 == revision
            && self.plan_content_sha256 == suite.plan_sha256()
            && self.suite_sha256 == suite.sha256()?
            && self.format == *format
            && self.rule == rule
            && self.assignment == *index
            && index.pins.mode == super::Mode::Simulated
            && program.source_sha256 == self.draft.source_sha256
            && budget.builds == 1
            && budget.trials == program.runs.len()
            && budget.stdout.as_ref().is_none_or(|recorded| {
                Stdout::fit(evidence.reply_bytes(), &index.pins, program.runs.len())
                    .is_ok_and(|derived| derived == *recorded)
            })
            && budget.model_calls == 0
            && budget.retries == 0
            && budget.project_operations == 0)
    }

    /// Recorded inputs are verified even after a withdrawal. This comparison
    /// deliberately does not consult the current catalog or an assignment.
    pub(super) fn matches(&self, record: &super::Record, source: &str) -> bool {
        self.supported()
            && record.version == 2
            && record.counted()
            && !record.held()
            && record.basis == self.basis
            && record.inputs.id == self.preparation
            && record.inputs.number == self.number
            && record.inputs.stdin_sha256 == self.request_sha256
            && record.inputs.schema_sha256 == self.schema_sha256
            && record.grant == self.author_grant
            && record.draft.as_ref() == Some(&self.draft)
            && digest(source.as_bytes()) == self.draft.source_sha256
            && record.inputs.binding.as_ref().is_some_and(|binding| {
                binding.plan_content_sha256 == self.plan_content_sha256
                    && binding.contract_sha256 == self.contract_sha256
                    && binding.guide_sha256 == self.guide_sha256
                    && binding.format == self.format
            })
    }
}

/// These bytes are retained for replay. Reading them grants nothing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Consent {
    pub terms: Terms,
    pub sha256: String,
}

/// Only the scripted terminal can issue this value. The original
/// commitment stays private even if the submitted record gets refreshed.
#[derive(Clone)]
pub(in super::super) struct Confirmation {
    pub record: Consent,
    confirmed_sha256: String,
}

impl Confirmation {
    #[cfg(test)]
    pub(in super::super) fn confirmed(terms: Terms, sha256: String) -> Self {
        Self {
            record: Consent {
                terms,
                sha256: sha256.clone(),
            },
            confirmed_sha256: sha256,
        }
    }

    pub(super) fn verify(&self, derived: &Terms) -> Result<&Consent> {
        require(
            *derived == self.record.terms
                && hash(derived)? == self.confirmed_sha256
                && self.record.sha256 == self.confirmed_sha256,
            "preview changed",
        )?;
        Ok(&self.record)
    }
}
