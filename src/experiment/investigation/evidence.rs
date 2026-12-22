//! A successful assessor call establishes one complete row. An exception,
//! missing capture or failed reference check never supplies a prediction.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::super::bundle::{Inputs, digest};
use super::super::evaluate::{Assessment, Contract, Evaluation, Failure, Step, Verdict, assess};
use super::super::process::{Capture, Status};
use super::super::unique;
use super::{Error, Rule, Spec, bytes, case, project, selection::decide};

const SCOPE: &str = "Only observed inputs and supplied predictions were checked. Other behavior and root cause remain unknown.";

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
    pub probe: String,
    pub input: Vec<u8>,
    #[serde(deserialize_with = "unique::map")]
    pub predictions: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(in crate::experiment) enum Stop {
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
    fn new(spec: &Spec, contract: &Contract) -> Self {
        Self {
            question: spec.question.clone(),
            first: spec.first.clone(),
            rule: spec.rule,
            scope: SCOPE.into(),
            observations: vec![],
            survivors: spec.predictions.keys().cloned().collect(),
            contradicted_by: BTreeMap::new(),
            largest_groups: BTreeMap::new(),
            unchecked: contract.cases.iter().map(|c| c.name.clone()).collect(),
            selection: None,
            stop_reason: None,
            correctness: Verdict::Unresolved,
        }
    }

    fn failed(&mut self, error: &Failure) {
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

    fn observe(&mut self, spec: &Spec, contract: &Contract, row: Observation) -> Result<(), Error> {
        self.unchecked.retain(|probe| *probe != row.probe);

        if row.input != row.after {
            self.correctness = Verdict::Rejected;
            self.observations.push(row);
            self.stop_reason = Some(Stop::InputMutated);
            return Ok(());
        }

        if row.actual != row.expected {
            self.correctness = Verdict::Rejected;
        } else if self.correctness != Verdict::Rejected {
            self.correctness = Verdict::Passed;
        }

        self.observations.push(row);
        let observations: Vec<_> = self
            .observations
            .iter()
            .map(|o| (o.probe.as_str(), o.actual.as_slice()))
            .collect();

        let decision = match self.rule {
            Rule::MinimaxV1 => decide(&spec.predictions, &observations),
        };

        self.survivors = decision.survivors;
        self.contradicted_by = decision.contradicted_by;

        if self.observations.len() == 1 {
            self.largest_groups = decision.largest_groups;
        }

        let Some(probe) = decision.selected else {
            self.stop_reason = Some(match self.survivors.len() {
                0 => Stop::InsufficientExplanations,
                1 => Stop::OneSurvivor,
                _ if self.observations.len() == 2 => Stop::ExperimentLimit,
                _ => Stop::Indistinguishable,
            });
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
            .map(|id| (id.clone(), spec.predictions[id][&probe].clone()))
            .collect();
        self.selection = Some(Selection {
            parent: parent.probe.clone(),
            parent_observation_sha256: digest(&serde_json::to_vec(parent)?),
            probe,
            input,
            predictions,
        });
        Ok(())
    }
}

fn verified_row(
    contract: &Contract,
    assessment: &Assessment,
    mode: Evaluation,
) -> Result<Observation, Failure> {
    let (baseline, candidate) = mode.checks();

    let invalid = || {
        Failure::Malformed(
            candidate.name(),
            "expected one bounded byte observation".into(),
        )
    };

    let ([case], [row]) = (
        contract.cases.as_slice(),
        assessment.observations.as_slice(),
    ) else {
        return Err(invalid());
    };

    Ok(Observation {
        probe: row.name.clone(),
        input: bytes(&case.input).ok_or_else(invalid)?,
        expected: bytes(&case.expected).ok_or_else(invalid)?,
        actual: bytes(&row.actual).ok_or_else(invalid)?,
        after: bytes(&row.after).ok_or_else(invalid)?,
        baseline,
        candidate,
    })
}

fn check(
    contract: &Contract,
    version: &Option<Capture>,
    mode: Evaluation,
    mut observe: impl FnMut(Step) -> Option<Capture>,
) -> Result<(Assessment, Observation), Failure> {
    // The two experiments share a tool version, never a baseline result.
    let assessment = assess(contract, mode, |step| match step {
        Step::Version => version.clone(),
        _ => observe(step),
    })?;
    let row = verified_row(contract, &assessment, mode)?;
    Ok((assessment, row))
}

pub(in crate::experiment) fn assess_probes(
    spec: &Spec,
    contract: &Contract,
    mut observe: impl FnMut(Step) -> Option<Capture>,
) -> Result<(Result<String, Failure>, Finding), Error> {
    let version = observe(Step::Version);
    let mut finding = Finding::new(spec, contract);
    let mut probe = spec.first.as_str();

    for mode in [Evaluation::Correctness, Evaluation::FollowUp] {
        let single = project(contract, probe)?;

        let (assessment, row) = match check(&single, &version, mode, &mut observe) {
            Ok(checked) => checked,
            Err(error) => {
                finding.failed(&error);
                return Ok((Err(error), finding));
            }
        };

        finding.observe(spec, contract, row)?;

        if finding.stop_reason.is_some() {
            // Only the tool is shared. This probe's verdict may disagree
            // with the combined evidence retained by the finding.
            return Ok((Ok(assessment.tool), finding));
        }

        probe = finding
            .selection
            .as_ref()
            .ok_or_else(|| Error::Invalid("missing follow-up decision".into()))?
            .probe
            .as_str();
    }

    Err(Error::Invalid("investigation exceeded two probes".into()))
}

// Replay follows the verified record. If the first observation changes, stop
// there, even when a different follow-up would now be more informative.
pub(in crate::experiment) fn repeat(
    inputs: &Inputs,
    finding: &Finding,
    mut invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    let version = Some(invoke(inputs, Step::Version));
    let mut tool = String::new();

    for (expected, mode) in finding
        .observations
        .iter()
        .zip([Evaluation::Correctness, Evaluation::FollowUp])
    {
        let single = inputs.for_probe(&expected.probe)?;
        let (assessment, row) = check(&single.checks.spec, &version, mode, |step| {
            Some(invoke(&single, step))
        })
        .map_err(|e| Error::Unresolved(format!("replay: {e}")))?;

        if &row != expected {
            return Err(Error::Disagreement(format!(
                "probe {}\nrecorded {:?} (after {:?})\nfresh {:?} (after {:?})",
                row.probe, expected.actual, expected.after, row.actual, row.after
            )));
        }

        tool = assessment.tool;
    }

    Ok(tool)
}
