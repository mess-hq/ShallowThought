//! One read-only interpretation of committed captures, shared by the
//! execution owner, offline inspection and portable verification.

use std::collections::BTreeSet;

use super::bundle::{Experiment, Record, Saved};
use super::evaluate::{Assessment, Contract, Evaluation, Failure, Step, Verdict, assess};
use super::investigation::{self, Finding, Turn, research::Context, synthesis::Terminal};
use super::plan::Plan;
use super::process::{Capture, Status};
use super::store::Journal;
use super::{Error, fixed_report};

pub(super) enum Outcome {
    Fixed(Result<Assessment, Failure>),
    Investigation {
        tool: Result<String, Failure>,
        finding: Box<Finding>,
    },
}

pub(super) struct Review {
    pub outcome: Outcome,
    pub missing: Option<Step>,
}

impl Review {
    pub fn journal(journal: &Journal, contract: &Contract) -> Result<Self, Error> {
        let mut ids = BTreeSet::new();

        for turn in journal.research_attempts() {
            if !ids.insert(&turn.id) {
                return Err(Error::Invalid("duplicate research attempt".into()));
            }
        }

        for intent in journal
            .completed
            .iter()
            .map(|c| &c.intent)
            .chain(&journal.pending)
        {
            if intent.command != intent.step.command()
                || !ids.insert(&intent.id)
                || (journal.investigation().is_some()
                    && !investigation::valid_attempt_id(&intent.id))
            {
                return Err(Error::Invalid(
                    "invalid command or duplicate attempt".into(),
                ));
            }
        }

        let review = Self::captures(journal, contract)?;
        let selection = review.finding().and_then(|f| f.selection.as_ref());

        if selection != journal.selection.as_ref()
            || review.finding().map_or(&[][..], |f| f.decisions.as_slice()) != journal.decisions
            || journal
                .pending
                .as_ref()
                .is_some_and(|p| review.required() != Some(p.step))
        {
            return Err(Error::Invalid("inconsistent recovery prefix".into()));
        }

        if let Some(attempt) = journal.synthesis.as_ref().and_then(|s| s.attempt())
            && !ids.insert(&attempt.id)
        {
            return Err(Error::Invalid("duplicate synthesis attempt".into()));
        }

        if let Some(checkpoint) = &journal.synthesis {
            checkpoint.verify(
                &Terminal::journal(journal, &review)?,
                journal.publication.is_some(),
            )?;
        }

        Ok(review)
    }

    // Only the writer can derive a choice before it exists in the journal.
    // It commits with the first capture for fixed predictions, or with the
    // research reply for predictions proposed after that capture.
    pub fn choices(journal: &Journal, contract: &Contract) -> Result<Box<Finding>, Error> {
        Self::captures(journal, contract)?
            .into_finding()
            .ok_or_else(|| Error::Invalid("missing investigation".into()))
    }

    fn captures(journal: &Journal, contract: &Contract) -> Result<Self, Error> {
        Self::read(
            journal.plan.as_ref(),
            contract,
            journal
                .completed
                .iter()
                .map(|c| (c.intent.step, &c.capture)),
            journal.closed.as_ref(),
            journal
                .research_attempts()
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    journal
                        .research_context(i, a.request.round())
                        .map(|ctx| (ctx, a))
                })
                .collect::<Result<_, _>>()?,
            "inconsistent recovery prefix",
        )
    }

    pub fn saved(saved: &Saved) -> Result<Self, Error> {
        let record = &saved.record;
        let evidence = record.investigation.as_ref();

        let mut turns = Vec::new();

        if let Some(evidence) = evidence {
            let attempts = evidence.research_attempts();
            for (index, attempt) in attempts.iter().enumerate() {
                let context = Context::at(
                    &evidence.run_id,
                    &evidence.approved_plan_id,
                    evidence.deadline_unix_ms,
                    &attempts[..index],
                    attempt.request.round(),
                    |step| record.parent_attempt(step),
                )?;
                turns.push((context, attempt));
            }
        }

        let review = Self::read(
            record.plan.as_ref(),
            &saved.experiment.inputs.checks.spec,
            saved
                .observations
                .iter()
                .map(|(step, capture)| (*step, capture)),
            evidence.and_then(|e| e.closed.as_ref()),
            turns,
            "inconsistent sequence of observations",
        )?;

        if review.required().is_some() || review.needs_research() {
            return Err(Error::Invalid(
                "inconsistent sequence of observations".into(),
            ));
        }

        if review.finding() != evidence.map(|e| &e.finding) {
            return Err(Error::Invalid(
                "recorded finding or selection disagrees with observations".into(),
            ));
        }

        if review.verdict() != record.verdict {
            return Err(Error::Invalid(
                "recorded verdict disagrees with observations".into(),
            ));
        }

        if let Some(checkpoint) = evidence.and_then(|e| e.synthesis.as_ref()) {
            checkpoint.verify(&Terminal::saved(record, &review)?, true)?;
        }

        if review.report(&saved.experiment, record)?.as_bytes() != saved.report {
            return Err(Error::Invalid("report.txt disagrees with evidence".into()));
        }

        Ok(review)
    }

    fn read<'a>(
        plan: Option<&Plan>,
        contract: &Contract,
        observations: impl Iterator<Item = (Step, &'a Capture)>,
        closed: Option<&Status>,
        turns: Vec<Turn<'_>>,
        invalid_sequence: &str,
    ) -> Result<Self, Error> {
        let uncertain = turns.last().is_some_and(|(_, a)| a.completion.is_none());
        let mut turns = turns.into_iter();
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

        let mut closed_before_research = false;

        let outcome = if let Some(spec) = plan.and_then(|p| p.effective.investigation.as_ref()) {
            let (mut tool, mut finding) =
                investigation::assess_probes(spec, contract, &mut turns, observe)?;

            if let Some(status) = closed
                && !uncertain
                && finding.pending_research.is_some()
            {
                closed_before_research = true;
                tool = Err(finding.close_research(status));
            }

            Outcome::Investigation {
                tool,
                finding: Box::new(finding),
            }
        } else {
            Outcome::Fixed(assess(contract, Evaluation::Timed, observe))
        };

        if tape.next().is_some()
            || turns.next().is_some()
            || closed.is_some_and(|s| {
                (missing.is_none() && !closed_before_research)
                    || !matches!(s, Status::Timeout | Status::Cancelled)
            })
        {
            return Err(Error::Invalid(invalid_sequence.into()));
        }

        Ok(Self { outcome, missing })
    }

    // A closed run can have a missing capture, but needs no further work.
    pub fn required(&self) -> Option<Step> {
        match self.failure() {
            Some(Failure::Missing(_)) => self.missing,
            _ => None,
        }
    }

    pub fn needs_research(&self) -> bool {
        self.finding().is_some_and(|f| f.pending_research.is_some())
    }

    pub fn finding(&self) -> Option<&Finding> {
        match &self.outcome {
            Outcome::Fixed(_) => None,
            Outcome::Investigation { finding, .. } => Some(finding),
        }
    }

    pub fn into_finding(self) -> Option<Box<Finding>> {
        match self.outcome {
            Outcome::Fixed(_) => None,
            Outcome::Investigation { finding, .. } => Some(finding),
        }
    }

    pub fn failure(&self) -> Option<&Failure> {
        match &self.outcome {
            Outcome::Fixed(result) => result.as_ref().err(),
            Outcome::Investigation { tool, .. } => tool.as_ref().err(),
        }
    }

    pub fn verdict(&self) -> Verdict {
        match &self.outcome {
            Outcome::Fixed(Ok(assessment)) => assessment.verdict(),
            Outcome::Investigation {
                tool: Ok(_),
                finding,
            } if finding.pending_research.is_none() => finding.correctness,
            _ => Verdict::Unresolved,
        }
    }

    pub fn describe(&self) -> String {
        match &self.outcome {
            Outcome::Fixed(Ok(assessment)) => assessment.describe(),
            Outcome::Investigation {
                tool: Ok(_),
                finding,
            } => finding.summary(),
            Outcome::Fixed(Err(e)) | Outcome::Investigation { tool: Err(e), .. } => e.to_string(),
        }
    }

    pub fn report(&self, experiment: &Experiment, record: &Record) -> Result<String, Error> {
        match (&self.outcome, &record.investigation) {
            (Outcome::Fixed(result), None) => Ok(fixed_report(experiment, record, result)),
            (Outcome::Investigation { tool, .. }, Some(evidence)) => {
                Ok(investigation::report(record, evidence, tool.as_deref()))
            }
            _ => Err(Error::Invalid(
                "report and review disagree on investigation".into(),
            )),
        }
    }
}
