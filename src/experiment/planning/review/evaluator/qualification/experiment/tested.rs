//! A passing result is a property of one complete recorded qualification.
//! Reapproval, another preparation or a later qualification changes the key.

use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Tested {
    pub basis: Basis,
    pub number: i64,
    pub draft: Digests,
    pub preparation: String,
    pub assignment: String,
    pub qualification: String,
    pub qualification_sha256: String,
    pub bundle_sha256: String,
    pub mode: Mode,
    pub selection: go::Selection,
    // Preserve exact historical v1 profiling event bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll_plan: Option<String>,
}

impl Tested {
    pub fn current(db: &Connection, review: &Review) -> Result<Self> {
        let assigned = review.applicability(None).assigned()?;
        let record = review.preparation(None).ok_or(Failure::Missing)?;
        ensure(
            assigned.entry.identity.executable(),
            "only the reviewed Sweep #92 comparison is supported",
        )?;
        let preparation = &record.inputs.id;
        let id = storage::latest(db, preparation)?.ok_or(Failure::Experiment(
            "a completed qualification is required first",
        ))?;
        let (tested, current) = Self::read(db, review, preparation, &id)?;
        // Offline replay can explain a simulation. It can never qualify
        // an installation for a new release preview or human acceptance.
        #[cfg(not(test))]
        ensure(
            tested.mode == Mode::Isolated,
            "synthetic evidence only. A reviewed isolated qualification is required",
        )?;
        ensure(
            current && tested.assignment == assigned.id,
            "assignment or qualification is historical",
        )?;
        Ok(tested)
    }

    pub fn verify(&self, db: &Connection) -> Result<bool> {
        let review = events::load(db, &self.basis.source.proposal)?;
        let (saved, current) = Self::read(db, &review, &self.preparation, &self.qualification)?;
        ensure(*self == saved, "recorded qualification changed")?;
        Ok(current)
    }

    fn read(db: &Connection, review: &Review, preparation: &str, id: &str) -> Result<(Self, bool)> {
        let state = storage::State::load(db, preparation, id)?;
        let reading = replay::read(db, review, state)?;
        let state = &reading.state;
        let terms = &state.consent.terms;

        let incomplete = || {
            Failure::Experiment(
                "need one settled isolated qualification with all 17 matches. See the checks view",
            )
        };

        let Some(storage::End::Published { bundle_sha256 }) = &state.end else {
            return Err(incomplete());
        };
        let boundary = terms.boundary.as_ref().ok_or_else(incomplete)?;
        let mode = terms.assignment.pins.mode;

        let assigned = review
            .preparations
            .assignments
            .get(terms.number)
            .ok_or_else(incomplete)?;

        if !matches!(mode, Mode::Isolated | Mode::Simulated)
            || !terms.timed()
            || terms.assignment_id.as_ref() != Some(&assigned.id)
            || state.held()
            || !reading.all_matched()
        {
            return Err(incomplete());
        }

        let tested = Self {
            basis: terms.basis.clone(),
            number: terms.number,
            draft: terms.draft.clone(),
            preparation: preparation.into(),
            assignment: terms.assignment_id.clone().ok_or_else(incomplete)?,
            qualification: id.into(),
            qualification_sha256: hash(state)?,
            bundle_sha256: bundle_sha256.clone(),
            mode,
            selection: boundary.selection.clone(),
            poll_plan: (terms.plan_content_sha256 == super::super::POLL.plan_sha256)
                .then(|| terms.plan_content_sha256.clone()),
        };
        Ok((tested, reading.current))
    }

    pub fn source(&self, review: &Review) -> Result<String> {
        let draft = review
            .preparation(None)
            .filter(|r| r.inputs.id == self.preparation)
            .and_then(|r| r.evaluator(review))
            .ok_or(Failure::Missing)?;
        ensure(
            digest(draft.source.as_bytes()) == self.draft.source_sha256,
            "the program has changed",
        )?;
        Ok(draft.source)
    }

    pub fn needs_review(&self) -> bool {
        crate::experiment::reviewed_controls::requires_review(
            self.basis.evaluator_review_required,
            self.poll_plan.as_deref(),
        )
    }

    pub fn describe(&self) -> String {
        let question = if self.poll_plan.is_some() {
            "Shorter polls · "
        } else {
            ""
        };

        format!(
            "{question}Plan v{} · {} · SHA-256 {}\nApproval {} · SHA-256 {}\nDraft {} · {}\nSource SHA-256 {}\nSubmission SHA-256 {}\n{}\n{} · 17/17 synthetic matches\nBundle SHA-256 {}\nBoundary report SHA-256 {}",
            self.basis.revision,
            self.basis.source.proposal,
            self.basis.plan_sha256,
            self.basis.decision,
            self.basis.decision_sha256,
            self.number,
            self.preparation,
            self.draft.source_sha256,
            self.draft.submission_sha256,
            self.assignment,
            self.qualification,
            self.bundle_sha256,
            self.selection.report_sha256,
        )
    }
}
