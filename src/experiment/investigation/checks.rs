//! Each probe requires a fresh reference and candidate capture. The same
//! checks protect the original run, saved evidence and trusted replay.

use super::super::bundle::Inputs;
use super::super::evaluate::{Assessment, Contract, Evaluation, Failure, Step, assess};
use super::super::process::Capture;
use super::evidence::{Finding, Observation, Stop, Turn};
use super::research::Request;
use super::{Error, Spec, bytes, project};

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
    // The experiments share a tool version, never a baseline result.
    let assessment = assess(contract, mode, |step| match step {
        Step::Version => version.clone(),
        _ => observe(step),
    })?;
    let row = verified_row(contract, &assessment, mode)?;
    Ok((assessment, row))
}

pub(in crate::experiment) fn assess_probes<'a>(
    spec: &Spec,
    contract: &Contract,
    turns: &mut impl Iterator<Item = Turn<'a>>,
    mut observe: impl FnMut(Step) -> Option<Capture>,
) -> Result<(Result<String, Failure>, Finding), Error> {
    let version = observe(Step::Version);
    let mut finding = Finding::new(spec, contract);
    let mut probe = spec.first.clone();

    for mode in Evaluation::PROBES {
        let single = project(contract, &probe)?;

        let (assessment, row) = match check(&single, &version, mode, &mut observe) {
            Ok(checked) => checked,
            Err(error) => {
                finding.failed(&error);
                return Ok((Err(error), finding));
            }
        };

        finding.record(spec, contract, mode, row)?;

        // A committed request for a rival opens a worker handoff before
        // another local pair. An outstanding intent always ends the prefix.
        while finding.pending_research.is_some() {
            if spec.challenges() && !Request::fits(spec, contract, &finding)? {
                finding.pending_research = None;
                finding.stop_reason = Some(Stop::RequestLimit);
                return Ok((
                    Err(Failure::Research(
                        "public request exceeds the byte limit".into(),
                    )),
                    finding,
                ));
            }

            let Some(turn) = turns.next() else { break };

            if let Some(failure) = finding.admit(spec, contract, turn)? {
                return Ok((Err(failure), finding));
            }

            if turn.1.completion.is_none() {
                break;
            }
        }

        if finding.pending_research.is_some() || finding.stop_reason.is_some() {
            // Only the tool is shared. This probe's verdict may disagree
            // with the combined evidence retained by the finding.
            return Ok((Ok(assessment.tool), finding));
        }

        probe = finding
            .latest_selection()
            .ok_or_else(|| Error::Invalid("missing follow-up decision".into()))?
            .probe
            .clone();
    }

    Err(Error::Invalid(
        "investigation exceeded the probe limit".into(),
    ))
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

    for (expected, mode) in finding.observations.iter().zip(Evaluation::PROBES) {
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
