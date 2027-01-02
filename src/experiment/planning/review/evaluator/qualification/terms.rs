//! Freeze a qualification from one snapshot. Neither a previous grant nor
//! a screen supplies a single term to the next derivation.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    Association, Basis, Digests, Failure, Result, Review, Selection, Signals,
    budget::{Budget, Stdout},
    digest, events, go, hash, require, storage,
};
use crate::experiment::{
    controls::{Evidence, Format, Index},
    execution::{Mode, valid_hash},
    planning::{Grant, review::slot_free},
    store,
};

const V1: &str = "simulated-qualification-v1";
const V2: &str = "simulated-qualification-v2";
const PURPOSE: &str = "simulated-qualification-v3";
const ISOLATED_V1: &str = "isolated-sweep-qualification-v1";
const ISOLATED_POLL: &str = "isolated-sweep-poll-qualification-v1";
const ISOLATED: &str = "isolated-sweep-qualification-v2";
// A release reader can verify this label. Only the test harness can issue it.
const SYNTHETIC: &str = "synthetic-sweep-qualification-v2";

impl super::Policy {
    fn purpose(&self, plan: &str) -> &'static str {
        match (self.boundary.is_some(), self.pins.mode) {
            (false, _) => PURPOSE,
            #[cfg(test)]
            (true, Mode::Simulated) => SYNTHETIC,
            (true, _) if plan == super::POLL.plan_sha256 => ISOLATED_POLL,
            (true, _) => ISOLATED,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Boundary {
    pub selection: go::Selection,
    pub issued_ms: u64,
    pub issued_tick: u64,
    pub starts: usize,
}

impl Boundary {
    pub fn origin(&self) -> go::Origin {
        go::Origin {
            issued_ms: self.issued_ms,
            issued_tick: self.issued_tick,
        }
    }
}

impl Association {
    /// Simulations supply the actual admission connection. The installed
    /// preview checks its writability separately from the read-only snapshot.
    #[cfg(test)]
    pub(in super::super) fn preview(
        &self,
        db: &mut Connection,
        signals: &Signals,
    ) -> Result<(Terms, Review)> {
        if db.is_readonly(rusqlite::MAIN_DB)? {
            return Err(Failure::ReadOnlyJournal);
        }

        self.snapshot(db, signals)
    }

    /// Drop the snapshot before asking for consent. Waiting for the human
    /// still consumes time on the operation's original clock.
    pub(super) fn snapshot(
        &self,
        db: &mut Connection,
        signals: &Signals,
    ) -> Result<(Terms, Review)> {
        let tx = db.transaction()?;
        slot_free(&tx)?;
        let id = format!("qualification-{}", store::random_id(&tx)?);
        let previous = storage::previous(&tx, &self.preparation)?;
        let mut review = events::load(&tx, &self.proposal)?;
        let (terms, _) = self.freeze(&review, &id, previous)?;
        // A second terminal may have finished a grant during the installation
        // check. Display only the verdict from the committed predecessor.
        review.read_qualifications(&tx);
        require(signals.stopped(&terms).is_none(), "cancelled or expired")?;
        Ok((terms, review))
    }

    pub(in super::super) fn derive(
        &self,
        db: &Connection,
        id: &str,
        previous: Option<String>,
    ) -> Result<(Terms, String)> {
        self.freeze(&events::load(db, &self.proposal)?, id, previous)
    }

    fn freeze(
        &self,
        review: &Review,
        id: &str,
        previous: Option<String>,
    ) -> Result<(Terms, String)> {
        review.preparations.intact()?;
        let selected = review.qualification(Some(self))?;
        selected.freeze(review, id, previous)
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
        let assigned = &self.verified.entry;
        let pins = &self.policy.pins;
        let mut ordinal = 0;
        let evidence = Evidence::freeze(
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

        #[cfg(test)]
        let evidence = if self.host.reverse {
            evidence.reverse_trials()?
        } else {
            evidence
        };

        let manifest = evidence.frozen(pins, &source)?;
        let (rule, index) = evidence.assignment();
        let checks = &assigned.checks;
        self.verify_mapping(rule, index)?;
        require(
            ordinal == 1 + self.cases && evidence.attempts().count() == ordinal,
            "budget",
        )?;
        let terms = Terms {
            purpose: self
                .policy
                .purpose(&assigned.identity.plan_content_sha256)
                .into(),
            boundary: self.policy.boundary.clone(),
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Terms {
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<Boundary>,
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
    pub(super) fn needs_review(&self) -> bool {
        crate::experiment::reviewed_controls::requires_review(
            self.basis.evaluator_review_required,
            Some(&self.plan_content_sha256),
        )
    }

    pub(super) fn timed(&self) -> bool {
        matches!(self.purpose.as_str(), ISOLATED | ISOLATED_POLL | SYNTHETIC)
    }

    fn supported(&self) -> bool {
        let pins = &self.assignment.pins;

        if let Some(boundary) = &self.boundary {
            let purpose = self.purpose.as_str();
            let poll = self.plan_content_sha256 == super::POLL.plan_sha256;
            let isolated = pins.mode == Mode::Isolated
                && if poll {
                    purpose == ISOLATED_POLL
                } else {
                    matches!(purpose, ISOLATED | ISOLATED_V1)
                };
            // Cold replay covers the original four scans only. Paired and
            // legacy simulations remain fixtures for the test reader.
            let synthetic = pins.mode == Mode::Simulated
                && match purpose {
                    SYNTHETIC => !poll || cfg!(test),
                    #[cfg(test)]
                    "synthetic-sweep-qualification-v1" => true,
                    _ => false,
                };

            return (isolated || synthetic)
                && self
                    .id
                    .strip_prefix("qualification-")
                    .is_some_and(|id| crate::experiment::planning::hex(id, 32))
                && (poll || self.plan_content_sha256 == super::SWEEP.plan_sha256)
                && self.target == go::TARGET
                && self
                    .assignment_id
                    .as_deref()
                    .and_then(|s| s.strip_prefix("assignment-"))
                    .is_some_and(valid_hash)
                && self.assignment.programs.len() == 1
                && self.assignment.programs[0].name == "saved-draft"
                && self
                    .assignment
                    .attempts()
                    .enumerate()
                    .all(|(i, id)| id == format!("{}-{}", self.id, i + 1))
                && self.budget.stdout.is_some()
                && self.budget.trials == 17
                && boundary.starts == 19
                && boundary.issued_ms.checked_add(go::WINDOW_MS) == Some(self.budget.deadline_ms)
                && boundary.selection.pins(pins.mode).is_ok_and(|p| p == *pins);
        }

        if pins.mode != Mode::Simulated {
            return false;
        }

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

/// Re-derive the confirmed digest on the owner. Neither the serialized
/// copy nor the current screen can update an earlier commitment.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Confirmation {
    pub(in super::super) record: Consent,
    confirmed_sha256: String,
}

impl Confirmation {
    pub(in crate::experiment) fn id(&self) -> &str {
        &self.record.terms.id
    }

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
