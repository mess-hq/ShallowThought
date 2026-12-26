//! A test host registers one preparation independently of the public
//! binding in its author request. Only the host chooses the suite, response
//! format and limits.

use super::*;
use crate::experiment::{
    controls::{Evidence, Format, Index},
    planning::review::evaluator::record::Record,
    reviewed_controls::REVERSAL,
};

const PURPOSE: &str = "simulated-qualification-v1";

/// Held by the harness, outside both the author's reply and the terminal.
pub(super) struct Association {
    pub name: &'static str,
    pub preparation: String,
    pub proposal: String,
    pub submission: String,
    pub contract: String,
    pub guide: String,
    pub format: Format,
}

impl Association {
    pub fn register(name: &'static str, record: &Record) -> Self {
        Self {
            name,
            preparation: record.inputs.id.clone(),
            proposal: record.basis.source.proposal.clone(),
            submission: record.draft.as_ref().unwrap().submission_sha256.clone(),
            contract: REVERSAL.contract_sha256.into(),
            guide: REVERSAL.guide_sha256.into(),
            format: Format::QuantitiesV1,
        }
    }

    /// Admission and every later boundary start at the real journal, with
    /// precisely the selection and plan match used by the local reader.
    pub fn derive(
        &self,
        db: &Connection,
        id: &str,
        previous: Option<String>,
    ) -> Result<(Terms, String)> {
        let review = events::load(db, &self.proposal)?;
        review.preparations.intact()?;
        let approval = review.handoff().map_err(|_| Failure::Refused("approval"))?;
        let basis = Basis::of(&approval);
        let record = review
            .preparation(None)
            .ok_or(Failure::Refused("missing"))?;
        let digests = record.draft.as_ref().ok_or(Failure::Refused("no draft"))?;
        require(
            record.counted()
                && record.basis == basis
                && record.inputs.id == self.preparation
                && digests.submission_sha256 == self.submission,
            "stale preparation",
        )?;
        let plan = &approval.revision.plan;
        let source = record
            .evaluator(&review)
            .ok_or(Failure::Refused("draft"))?
            .source;
        let fixture = self.checked(&review, record, &source)?;
        let suite_sha256 = fixture.suite.sha256()?;
        let pins = double::pins();
        let mut ordinal = 0;
        let evidence = Evidence::freeze(
            fixture.suite,
            basis.revision as u64,
            self.format.clone(),
            pins.clone(),
            [(self.name, source.as_str())],
            |_| {
                ordinal += 1;
                format!("{id}-{ordinal}")
            },
        )?
        .reverse_trials()?;
        let manifest = evidence.frozen(&pins, &source)?;
        let (rule, index) = evidence.assignment();
        require(ordinal == 1 + REVERSAL.count, "budget")?;
        let terms = Terms {
            purpose: PURPOSE.into(),
            id: id.into(),
            previous,
            basis,
            preparation: record.inputs.id.clone(),
            number: record.inputs.number,
            draft: digests.clone(),
            constraints: plan.constraints.clone(),
            permissions: plan.permissions.clone(),
            plan_content_sha256: hash(plan)?,
            contract_sha256: self.contract.clone(),
            guide_sha256: self.guide.clone(),
            format: self.format.clone(),
            suite_sha256,
            manifest_sha256: digest(manifest.as_bytes()),
            rule: rule.into(),
            assignment: index.clone(),
            budget: Budget {
                builds: 1,
                trials: REVERSAL.count,
                model_calls: 0,
                project_operations: 0,
                deadline_ms: 10_000,
                retries: 0,
            },
        };
        Ok((terms, manifest))
    }

    fn checked(&self, review: &Review, record: &Record, source: &str) -> Result<Reversal> {
        let reviewed = REVERSAL.verified().map_err(Failure::Refused)?;
        require(
            record.version == 2 && record.inputs.binding.as_ref() == Some(&reviewed),
            "missing or different author contract",
        )?;
        require(
            matches!(self.name, CORRECTED | ENDPOINTS)
                && review.controls_for(record) == Some(&REVERSAL)
                && self.contract == REVERSAL.contract_sha256
                && self.guide == REVERSAL.guide_sha256
                && self.format == Format::QuantitiesV1,
            "no trusted association",
        )?;
        let fixture = Reversal::fixture(self.name);
        require(
            source == fixture.source && fixture.suite.sha256()? == REVERSAL.suite_sha256,
            "unrecognized source or controls",
        )?;
        Ok(fixture)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Budget {
    pub builds: usize,
    pub trials: usize,
    pub model_calls: usize,
    pub project_operations: usize,
    /// Absolute on the injected clock. Waiting at the prompt costs time.
    pub deadline_ms: u64,
    pub retries: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Terms {
    pub purpose: String,
    pub id: String,
    pub previous: Option<String>,
    pub basis: Basis,
    pub preparation: String,
    pub number: i64,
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
    pub budget: Budget,
}

impl Terms {
    pub fn confirm(
        self,
        home: &Home,
        lines: &[&str],
        waiting: impl FnOnce(),
    ) -> (Option<Confirmation>, String) {
        let sha256 = hash(&self).unwrap();
        let summary = self.summary(&sha256);
        let details = format!(
            "Exact simulation terms\n{}\n",
            serde_json::to_string_pretty(&self).unwrap()
        );
        let (confirmed, screen) = session::scripted_consent(
            &home.lab.home,
            &summary,
            &details,
            lines,
            &home.signals.cancelled,
            waiting,
        );
        let confirmation = confirmed.then(|| Confirmation {
            record: Consent {
                terms: self,
                sha256: sha256.clone(),
            },
            confirmed_sha256: sha256,
        });
        (confirmation, screen)
    }

    fn summary(&self, sha256: &str) -> String {
        let pins = &self.assignment.pins;
        let max = &self.budget;
        let basis = &self.basis;
        let lines = [
            format!("SIMULATION ONLY · {} · single use", self.id),
            format!(
                "Plan v{} · {} · Draft {} · {}",
                basis.revision, basis.decision, self.number, self.preparation
            ),
            format!(
                "Author request v{} · independent fixture association · submission SHA-256 {}",
                self.draft.version, self.draft.submission_sha256
            ),
            format!(
                "Source SHA-256 {} · {}",
                self.draft.source_sha256, self.assignment.programs[0].name
            ),
            format!("Challenge    {} {}", REVERSAL.challenge, REVERSAL.collector),
            format!(
                "Maximum      {} build · up to {} synthetic trials · {} model calls · {} project operations",
                max.builds, max.trials, max.model_calls, max.project_operations
            ),
            format!(
                "Runner       {} · {} · {}",
                pins.runner, pins.policy, pins.toolchain
            ),
            format!(
                "Build limits {}",
                serde_json::to_string(&pins.build).unwrap()
            ),
            format!("Trial limits {}", serde_json::to_string(&pins.run).unwrap()),
            format!(
                "Deadline     {} ms on the simulation clock · {} retries",
                max.deadline_ms, max.retries
            ),
            format!(
                "Constraints  {}\nPermissions  {}",
                self.constraints, self.permissions
            ),
            format!(
                "Separate design and author grants · evaluator review required = {}",
                basis.evaluator_review_required
            ),
            format!("Preview SHA-256 {sha256} · I to inspect the exact terms and ordered attempts"),
            "No saved source will run. Only simulated records can be produced.".into(),
        ];
        lines.join("\n")
    }
}

/// These bytes are retained for replay. Reading them grants nothing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Consent {
    pub terms: Terms,
    pub sha256: String,
}

/// Only the scripted terminal can issue this value. The original
/// commitment stays private even if the submitted record gets refreshed.
#[derive(Clone)]
pub(super) struct Confirmation {
    pub record: Consent,
    confirmed_sha256: String,
}

impl Confirmation {
    pub fn verify(&self, derived: &Terms) -> Result<&Consent> {
        require(
            *derived == self.record.terms
                && hash(derived)? == self.confirmed_sha256
                && self.record.sha256 == self.confirmed_sha256,
            "preview changed",
        )?;
        Ok(&self.record)
    }
}
