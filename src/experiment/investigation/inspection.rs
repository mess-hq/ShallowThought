//! Read-only views of a checked investigation. The saved report remains the
//! audit record. Both views use the same predictions, in commitment order.

mod brief;
mod details;
mod resources;
mod summary;

use super::super::bundle::Record;
use super::super::escape::{excerpt, preview};
use super::super::evaluate::Failure;
use super::evidence::Finding;
use super::history::{Check, History, Hypothesis};
use super::research::{Attempt, Completion, Stage, difference};
use super::{Error, count};

// The default view fits a standard terminal, whatever its actual size.
const WIDTH: usize = 80;
const HEIGHT: usize = 24;
// One line for the question, leaving a column for an ellipsis.
const QUESTION: usize = WIDTH - 1;

// Verification refuses a saved attempt without a completion. Settle that
// once so no view has to describe unfinished work.
struct Settled<'a> {
    stage: Stage,
    done: &'a Completion,
}

impl<'a> Settled<'a> {
    fn new(attempt: &'a Attempt) -> Result<Self, Error> {
        let done = attempt
            .completion
            .as_ref()
            .ok_or_else(|| Error::Invalid("missing research completion".into()))?;
        Ok(Self {
            stage: attempt.request.stage(),
            done,
        })
    }
}

pub(in crate::experiment) fn inspect(
    record: &Record,
    finding: &Finding,
    failure: Option<&Failure>,
    details: bool,
) -> Result<String, Error> {
    let spec = record
        .plan
        .as_ref()
        .and_then(|p| p.effective.investigation.as_ref());
    let Some((spec, evidence)) = spec.zip(record.investigation.as_ref()) else {
        return Err(Error::Invalid("missing investigation".into()));
    };
    let history = History::new(finding, spec.predictions.as_ref());
    let attempts = evidence
        .research_attempts()
        .iter()
        .map(Settled::new)
        .collect::<Result<Vec<_>, _>>()?;
    let brief = evidence
        .synthesis
        .as_ref()
        .map(brief::Brief::read)
        .transpose()?;
    let worker = spec
        .research
        .as_ref()
        .filter(|_| spec.format().version == super::research::PORTABLE)
        .and_then(|policy| {
            let live = policy.runtime.live()?;

            // This view has one line to spare. The model ID implies the
            // provider, so an option takes the room of its label.
            let selected = match live.requested() {
                none if none.is_empty() => policy.runtime.description(),
                options => format!("{}{options}", live.model),
            };

            let label = format!("Worker      {selected} · CLI {} declared", live.cli_version);
            Some(excerpt(&label, WIDTH - 1))
        });
    let mut lines = summary::lines(
        &history,
        record.verdict,
        failure,
        &attempts,
        brief.as_ref(),
        worker,
    );

    if details {
        if let Some(result) = &brief {
            result.details(&mut lines, &history)?;
        }

        details::append(
            &mut lines,
            &history,
            &attempts,
            failure,
            &record.limitations,
            evidence.synthesis.as_ref(),
        );
    } else if brief.as_ref().and_then(|b| b.answer()).is_some() {
        lines.push(
            "Use --details for citations and checks or --verbose for the audit record.".into(),
        );
    } else {
        lines.push("Use --details for the checks or --verbose for the audit record.".into());
    }

    Ok(lines.join("\n"))
}

fn first_difference(expected: &[u8], actual: &[u8]) -> Option<(usize, String, String)> {
    let offset = difference(expected, actual)?;
    let byte = |bytes: &[u8]| match bytes.get(offset) {
        Some(value) => format!("{value:02X}"),
        None => "missing".to_owned(),
    };
    Some((offset, byte(expected), byte(actual)))
}

#[cfg(test)]
mod tests;
