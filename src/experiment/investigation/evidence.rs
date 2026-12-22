//! A successful assessor call establishes one complete row. An exception,
//! missing capture or failed reference check never supplies a prediction.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::super::bundle::digest;
use super::super::evaluate::{Contract, Evaluation, Failure, Step, Verdict};
use super::super::process::Status;
use super::super::unique;
use super::research::{Attempt, Context, Disposition, FailureKind, Proposal, Stage};
use super::selection::{self, Decision, Predictions};
use super::{Error, Rule, Spec, bytes, case};

const SCOPE: &str = "Only observed inputs and supplied predictions were checked. Other behavior and root cause remain unknown.";

pub(in crate::experiment) type Turn<'a> = (Context<'a>, &'a Attempt);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Choice {
    pub stage: Stage,
    pub response_id: String,
    pub incumbent: Option<String>,
    pub proposal: Proposal,
    #[serde(deserialize_with = "unique::map")]
    pub largest_groups: BTreeMap<String, usize>,
    pub selection: Option<Selection>,
}

// Research can stop short after a selection has been tested. That is a
// separate fact from correctness and from the integrity of the evidence.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Incomplete {
    pub stage: Stage,
    pub reason: FailureKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Observation {
    pub probe: String,
    pub input: Vec<u8>,
    pub expected: Vec<u8>,
    pub actual: Vec<u8>,
    pub after: Vec<u8>,
    pub baseline: Step,
    pub candidate: Step,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Selection {
    pub parent: String,
    pub parent_observation_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_id: Option<String>,
    pub probe: String,
    pub input: Vec<u8>,
    #[serde(deserialize_with = "unique::map")]
    pub predictions: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Stop {
    FirstMatch,
    MultipleSurvivors,
    InputsExhausted,
    IncumbentSurvived,
    ReopenLimit,
    Abstained,
    RequestLimit,
    InvalidProposal,
    WorkerFailed,
    InsufficientExplanations,
    OneSurvivor,
    Indistinguishable,
    ExperimentLimit,
    InputMutated,
    InvalidEvidence,
    DeadlineExpired,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Finding {
    pub question: String,
    pub first: String,
    pub rule: Rule,
    pub scope: String,
    pub observations: Vec<Observation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<Proposal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_research: Option<Stage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete: Option<Incomplete>,
    pub survivors: Vec<String>,
    #[serde(deserialize_with = "unique::map")]
    pub contradicted_by: BTreeMap<String, String>,
    #[serde(deserialize_with = "unique::map")]
    pub largest_groups: BTreeMap<String, usize>,
    // Permitted probes without a verified observation, in contract order.
    // One can have been launched and failed.
    pub unchecked: Vec<String>,
    pub selection: Option<Selection>,
    pub stop_reason: Option<Stop>,
    pub correctness: Verdict,
}

// Keep the correctness of the observed cases separate from whether the
// follow-up question was resolved. A failed second tool cannot undo a rejection.
impl Finding {
    pub(super) fn new(spec: &Spec, contract: &Contract) -> Self {
        Self {
            question: spec.question.clone(),
            first: spec.first.clone(),
            rule: spec.rule,
            scope: if spec.research.is_some() {
                "Only a new observation can test worker predictions. Other inputs and root cause remain open.".into()
            } else {
                SCOPE.into()
            },
            observations: vec![],
            proposal: None,
            decisions: Vec::new(),
            pending_research: None,
            incomplete: None,
            survivors: spec
                .predictions
                .iter()
                .flat_map(|rows| rows.keys().cloned())
                .collect(),
            contradicted_by: BTreeMap::new(),
            largest_groups: BTreeMap::new(),
            unchecked: contract.cases.iter().map(|c| c.name.clone()).collect(),
            selection: None,
            stop_reason: None,
            correctness: Verdict::Unresolved,
        }
    }

    pub(super) fn failed(&mut self, error: &Failure) {
        self.stop_reason = match error {
            Failure::Missing(_) => None,
            Failure::Tool {
                status: Status::Cancelled,
                ..
            } => Some(Stop::Cancelled),
            Failure::Tool {
                status: Status::Timeout,
                ..
            } => Some(Stop::DeadlineExpired),
            _ => Some(Stop::InvalidEvidence),
        };

        if self.correctness != Verdict::Rejected {
            self.correctness = Verdict::Unresolved;
        }
    }

    pub(super) fn record(
        &mut self,
        spec: &Spec,
        contract: &Contract,
        mode: Evaluation,
        row: Observation,
    ) -> Result<(), Error> {
        self.observe(row);

        if self.stop_reason.is_some() {
            return Ok(());
        }

        if mode == Evaluation::Correctness {
            return self.initial(spec, contract);
        }

        self.compare(spec)
    }

    pub fn close_research(&mut self, status: &Status) -> Failure {
        self.pending_research = None;
        let failure = Failure::Tool {
            step: "research",
            status: status.clone(),
            diagnostic: String::new(),
        };
        self.failed(&failure);
        failure
    }

    fn observe(&mut self, row: Observation) {
        self.unchecked.retain(|probe| *probe != row.probe);

        if row.input != row.after {
            self.correctness = Verdict::Rejected;
            self.observations.push(row);
            self.stop_reason = Some(Stop::InputMutated);
            return;
        }

        if row.actual != row.expected {
            self.correctness = Verdict::Rejected;
        } else if self.correctness != Verdict::Rejected {
            self.correctness = Verdict::Passed;
        }

        self.observations.push(row);
    }

    fn initial(&mut self, spec: &Spec, contract: &Contract) -> Result<(), Error> {
        let first = self.observations.first().ok_or_else(missing_choice)?;

        if let Some(rows) = &spec.predictions {
            let decision = selection::decide(rows, &[(&first.probe, &first.actual)]);
            self.selection = self.select(contract, rows, &decision, None)?;
            self.survivors = decision.survivors;
            self.contradicted_by = decision.contradicted_by;
            self.largest_groups = decision.largest_groups;
            if self.selection.is_none() {
                self.finish();
            }
        } else if self.correctness == Verdict::Passed {
            self.stop_reason = Some(Stop::FirstMatch);
        } else {
            self.pending_research = Some(Stage::Propose);
        }

        Ok(())
    }

    fn select(
        &self,
        contract: &Contract,
        predictions: &Predictions,
        decision: &Decision,
        response_id: Option<String>,
    ) -> Result<Option<Selection>, Error> {
        let Some(probe) = &decision.selected else {
            return Ok(None);
        };

        let parent = self.observations.last().ok_or_else(missing_choice)?;
        let input = bytes(&case(contract, probe)?.input)
            .ok_or_else(|| Error::Invalid("invalid follow-up input".into()))?;
        // Both keys come from the complete matrix validated at freeze and on read.
        let predictions = decision
            .survivors
            .iter()
            .map(|id| (id.clone(), predictions[id][probe].clone()))
            .collect();
        Ok(Some(Selection {
            parent: parent.probe.clone(),
            parent_observation_sha256: digest(&serde_json::to_vec(parent)?),
            response_id,
            probe: probe.clone(),
            input,
            predictions,
        }))
    }

    fn finish(&mut self) {
        self.stop_reason = Some(match self.survivors.len() {
            0 => Stop::InsufficientExplanations,
            1 => Stop::OneSurvivor,
            _ if self.observations.len() == 2 => Stop::ExperimentLimit,
            _ => Stop::Indistinguishable,
        });
    }

    pub(super) fn admit(
        &mut self,
        spec: &Spec,
        contract: &Contract,
        (context, attempt): Turn<'_>,
    ) -> Result<Option<Failure>, Error> {
        let stage = self.pending_research.ok_or_else(missing_choice)?;
        let proposal = attempt.verify(context, spec, contract, self)?;

        let Some(done) = &attempt.completion else {
            return Ok(None);
        };
        self.pending_research = None;

        let Some(reply) = proposal else {
            self.stop_reason = Some(match done.disposition {
                Disposition::Cancelled => Stop::Cancelled,
                Disposition::Expired => Stop::DeadlineExpired,
                Disposition::Invalid { .. } => Stop::InvalidProposal,
                _ => Stop::WorkerFailed,
            });

            // A verified pair has already tested a selection. A worker that
            // fails afterwards leaves research incomplete, not the result.
            if stage != Stage::Propose
                && let Disposition::Failed(reason) = done.disposition
            {
                self.incomplete = Some(Incomplete { stage, reason });
                return Ok(None);
            }

            return Ok(Some(Failure::Research(done.disposition.describe())));
        };
        let mut rows = reply.predictions();

        if rows.is_empty() {
            self.stop_reason = Some(Stop::Abstained);
        } else if let Some((id, row)) = attempt.request.frozen_row() {
            // Verification rebuilt this row from the original claim and
            // projected it onto the same unused inputs as the new reply.
            rows.insert(id, row);
        }

        let decision = selection::choose(&rows);
        let selection = self.select(contract, &rows, &decision, Some(done.response_id.clone()))?;

        if spec.challenges() {
            // A proposed rival is untested until the next observation.
            // Keep the last tested survivors separate from the new rows.
            self.decisions.push(Choice {
                stage,
                response_id: done.response_id.clone(),
                incumbent: self.survivors.first().cloned(),
                proposal: reply,
                largest_groups: decision.largest_groups,
                selection,
            });
        } else {
            self.survivors = decision.survivors;
            self.largest_groups = decision.largest_groups;
            self.selection = selection;
            self.proposal = Some(reply);
        }

        Ok(None)
    }

    pub(in crate::experiment) fn latest_selection(&self) -> Option<&Selection> {
        self.decisions
            .last()
            .and_then(|d| d.selection.as_ref())
            .or(self.selection.as_ref())
    }

    fn compare(&mut self, spec: &Spec) -> Result<(), Error> {
        if let Some(rows) = &spec.predictions {
            let observed: Vec<_> = self
                .observations
                .iter()
                .map(|row| (row.probe.as_str(), row.actual.as_slice()))
                .collect();
            (self.survivors, self.contradicted_by) = selection::classify(rows, &observed);
            self.finish();
            return Ok(());
        }

        // Classify only the frozen predictions for this test. Earlier
        // observations motivated the new rows and cannot test them.
        let selected = self.latest_selection().ok_or_else(missing_choice)?;
        let row = self.observations.last().ok_or_else(missing_choice)?;

        if selected.probe != row.probe {
            return Err(missing_choice());
        }

        let (survivors, contradicted): (Vec<_>, Vec<_>) = selected
            .predictions
            .keys()
            .cloned()
            .partition(|id| selected.predictions[id] == row.actual);
        self.survivors = survivors;
        self.contradicted_by
            .extend(contradicted.into_iter().map(|id| (id, row.probe.clone())));

        let Some(choice) = self.decisions.last() else {
            self.finish();
            return Ok(());
        };

        match choice.stage {
            Stage::Propose if self.survivors.is_empty() => self.finish(),
            Stage::Propose if self.survivors.len() > 1 => {
                self.stop_reason = Some(Stop::MultipleSurvivors)
            }
            Stage::Challenge
                if choice
                    .incumbent
                    .as_ref()
                    .is_some_and(|id| self.survivors.contains(id)) =>
            {
                self.stop_reason = Some(Stop::IncumbentSurvived);
            }
            Stage::Reopen if self.survivors.is_empty() => self.finish(),
            Stage::Reopen => self.stop_reason = Some(Stop::ReopenLimit),
            _ if self.unchecked.is_empty() => self.stop_reason = Some(Stop::InputsExhausted),
            Stage::Propose => self.pending_research = Some(Stage::Challenge),
            Stage::Challenge => self.pending_research = Some(Stage::Reopen),
        }

        Ok(())
    }
}

fn missing_choice() -> Error {
    Error::Invalid("missing or inconsistent research decision".into())
}
