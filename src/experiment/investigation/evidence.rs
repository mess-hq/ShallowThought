//! A successful assessor call establishes one complete row. An exception,
//! missing capture or failed reference check never supplies a prediction.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::super::bundle::digest;
use super::super::evaluate::{Contract, Evaluation, Failure, Step, Verdict};
use super::super::process::Status;
use super::super::unique;
use super::research::{Attempt, Context, Disposition, Proposal};
use super::selection::{self, Decision, Predictions};
use super::{Error, Rule, Spec, bytes, case};

const SCOPE: &str = "Only observed inputs and supplied predictions were checked. Other behavior and root cause remain unknown.";

pub(super) type Turn<'a> = Option<(Context<'a>, &'a Attempt)>;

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
    Abstained,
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
        turn: Turn<'_>,
    ) -> Result<Option<Failure>, Error> {
        self.observe(row);

        if mode == Evaluation::Correctness
            && turn.is_some()
            && (spec.research.is_none()
                || self.stop_reason.is_some()
                || self.correctness != Verdict::Rejected)
        {
            return Err(Error::Invalid(
                "research without a verified mismatch".into(),
            ));
        }

        if self.stop_reason.is_some() {
            return Ok(None);
        }

        if mode == Evaluation::Correctness {
            return self.choose(spec, contract, turn);
        }

        self.compare(spec)?;
        Ok(None)
    }

    pub fn close_research(&mut self, status: &Status) -> Failure {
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

    fn apply(
        &mut self,
        contract: &Contract,
        predictions: &Predictions,
        decision: Decision,
        response_id: Option<String>,
    ) -> Result<(), Error> {
        self.survivors = decision.survivors;
        self.contradicted_by = decision.contradicted_by;
        self.largest_groups = decision.largest_groups;

        let Some(probe) = decision.selected else {
            self.finish();
            return Ok(());
        };

        let [parent] = self.observations.as_slice() else {
            return Err(Error::Invalid("follow-up requires one observation".into()));
        };
        let input = bytes(&case(contract, &probe)?.input)
            .ok_or_else(|| Error::Invalid("invalid follow-up input".into()))?;
        // Both keys come from the complete matrix validated at freeze and on read.
        let predictions = self
            .survivors
            .iter()
            .map(|id| (id.clone(), predictions[id][&probe].clone()))
            .collect();
        self.selection = Some(Selection {
            parent: parent.probe.clone(),
            parent_observation_sha256: digest(&serde_json::to_vec(parent)?),
            response_id,
            probe,
            input,
            predictions,
        });
        Ok(())
    }

    fn finish(&mut self) {
        self.stop_reason = Some(match self.survivors.len() {
            0 => Stop::InsufficientExplanations,
            1 => Stop::OneSurvivor,
            _ if self.observations.len() == 2 => Stop::ExperimentLimit,
            _ => Stop::Indistinguishable,
        });
    }

    fn choose(
        &mut self,
        spec: &Spec,
        contract: &Contract,
        turn: Turn<'_>,
    ) -> Result<Option<Failure>, Error> {
        let [first] = self.observations.as_slice() else {
            return Err(Error::Invalid("missing first observation".into()));
        };

        if let Some(rows) = &spec.predictions {
            let decision = selection::decide(rows, &[(&first.probe, &first.actual)]);
            self.apply(contract, rows, decision, None)?;
            return Ok(None);
        }

        if self.correctness == Verdict::Passed {
            self.stop_reason = Some(Stop::FirstMatch);
            return Ok(None);
        }

        let Some((context, attempt)) = turn else {
            return Ok(Some(Failure::ResearchPending));
        };
        let proposal = attempt.verify(context, spec, contract, first)?;

        let Some(done) = &attempt.completion else {
            return Ok(Some(Failure::ResearchPending));
        };
        let Some(reply) = proposal else {
            self.stop_reason = Some(match done.disposition {
                Disposition::Cancelled => Stop::Cancelled,
                Disposition::Expired => Stop::DeadlineExpired,
                Disposition::Invalid { .. } => Stop::InvalidProposal,
                _ => Stop::WorkerFailed,
            });
            return Ok(Some(Failure::Research(done.disposition.describe())));
        };

        if reply.explanations.is_empty() {
            self.stop_reason = Some(Stop::Abstained);
        } else {
            let rows = reply.predictions();
            let decision = selection::choose(&rows);
            self.apply(contract, &rows, decision, Some(done.response_id.clone()))?;
        }

        self.proposal = Some(reply);
        Ok(None)
    }

    fn compare(&mut self, spec: &Spec) -> Result<(), Error> {
        let observed: Vec<_> = self
            .observations
            .iter()
            .map(|row| (row.probe.as_str(), row.actual.as_slice()))
            .collect();

        let (survivors, contradicted) = if let Some(rows) = &spec.predictions {
            selection::classify(rows, &observed)
        } else {
            let reply = self
                .proposal
                .as_ref()
                .ok_or_else(|| Error::Invalid("missing prior proposal".into()))?;
            selection::classify(&reply.predictions(), &observed[1..])
        };

        self.survivors = survivors;
        self.contradicted_by = contradicted;
        self.finish();
        Ok(())
    }
}
