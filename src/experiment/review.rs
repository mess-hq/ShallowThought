//! One read-only interpretation of committed captures, shared by the
//! execution owner, offline inspection and portable verification.

use super::bundle::Saved;
use super::evaluate::{Assessment, Contract, Evaluation, Failure, Step, Verdict, assess};
use super::investigation::{self, Finding};
use super::plan::Plan;
use super::process::{Capture, Status};
use super::store::Journal;
use super::{Error, report};

pub(super) struct Review {
    pub result: Result<Assessment, Failure>,
    pub finding: Option<Box<Finding>>,
    pub missing: Option<Step>,
}

impl Review {
    pub fn journal(journal: &Journal, contract: &Contract) -> Result<Self, Error> {
        Self::read(
            journal.plan.as_ref(),
            contract,
            journal
                .completed
                .iter()
                .map(|c| (c.intent.step, &c.capture)),
            journal.closed.as_ref(),
            "inconsistent recovery prefix",
        )
    }

    pub fn saved(saved: &Saved) -> Result<Self, Error> {
        let record = &saved.record;
        let evidence = record.investigation.as_ref();
        let review = Self::read(
            record.plan.as_ref(),
            &saved.experiment.inputs.checks.spec,
            saved
                .observations
                .iter()
                .map(|(step, capture)| (*step, capture)),
            evidence.and_then(|e| e.closed.as_ref()),
            "inconsistent sequence of observations",
        )?;

        if matches!(review.result, Err(Failure::Missing(_))) {
            return Err(Error::Invalid(
                "inconsistent sequence of observations".into(),
            ));
        }

        if review.finding.as_deref() != evidence.map(|e| &e.finding) {
            return Err(Error::Invalid(
                "recorded finding or selection disagrees with observations".into(),
            ));
        }

        if review.verdict() != record.verdict {
            return Err(Error::Invalid(
                "recorded verdict disagrees with observations".into(),
            ));
        }

        if report(&saved.experiment, record, &review.result).as_bytes() != saved.report {
            return Err(Error::Invalid("report.txt disagrees with evidence".into()));
        }

        Ok(review)
    }

    fn read<'a>(
        plan: Option<&Plan>,
        contract: &Contract,
        observations: impl Iterator<Item = (Step, &'a Capture)>,
        closed: Option<&Status>,
        invalid_sequence: &str,
    ) -> Result<Self, Error> {
        let mut tape = observations.peekable();
        let mut missing = None;

        let observe = |step| {
            tape.next_if(|(actual, _)| *actual == step)
                .map(|(_, capture)| capture.clone())
                .or_else(|| {
                    missing = Some(step);
                    closed.cloned().map(Capture::stopped)
                })
        };

        let (result, finding) =
            if let Some(spec) = plan.and_then(|p| p.effective.investigation.as_ref()) {
                let (result, finding) = investigation::assess_probes(spec, contract, observe)?;
                (result, Some(Box::new(finding)))
            } else {
                (assess(contract, Evaluation::Timed, observe), None)
            };

        if tape.next().is_some()
            || closed.is_some_and(|s| {
                missing.is_none() || !matches!(s, Status::Timeout | Status::Cancelled)
            })
        {
            return Err(Error::Invalid(invalid_sequence.into()));
        }

        Ok(Self {
            result,
            finding,
            missing,
        })
    }

    pub fn verdict(&self) -> Verdict {
        match (&self.result, &self.finding) {
            (Err(_), _) => Verdict::Unresolved,
            (Ok(_), Some(finding)) => finding.correctness,
            (Ok(assessment), None) => assessment.verdict(),
        }
    }

    pub fn describe(&self) -> String {
        match (&self.result, &self.finding) {
            (Err(e), _) => e.to_string(),
            (Ok(_), Some(finding)) => finding.summary(),
            (Ok(assessment), None) => assessment.describe(),
        }
    }
}
