//! Run a single trusted local experiment or reproduce its correctness checks.
//! Replay requires the caller to trust the retained code. Checksums detect
//! corruption, but cannot establish the origin of a bundle.

mod bundle;
mod evaluate;
mod process;
#[cfg(test)]
mod tests;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use bundle::{Experiment, Inputs, Record, Saved, Staging};
use evaluate::{Assessment, Failure, Step, Verdict, assess};
use process::{BUDGET, Capture, Local};

// Scratch, staging and the published bundle can contain source and diagnostics.
fn private_dir(parent: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(".tho-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
}

/// A command can fail without establishing whether a candidate is correct.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("experiment I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("UNRESOLVED — {0}")]
    Unresolved(String),
    #[error("REPLAY DISAGREEMENT\n{0}")]
    Disagreement(String),
}

/// Freeze a submission and the adjacent trusted contract, then run them once.
pub fn run(
    submission: &Path,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let runner = Local::new(cancel, Instant::now() + BUDGET)?;
    run_with(submission, out, build, |inputs, step| {
        runner.invoke(inputs, step)
    })
}

fn run_with(
    submission: &Path,
    out: &Path,
    build: &str,
    mut invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    let experiment = Experiment::load(submission, false)?;
    let mut staging = Staging::freeze(out, &experiment.inputs, build)?;
    let mut attempts = Vec::new();
    let result = assess(&experiment.contract, true, |step| {
        let start = Instant::now();
        let capture = invoke(&experiment.inputs, step);
        attempts.push((step, start.elapsed().as_millis() as u64, capture.clone()));
        Some(capture)
    });
    for (step, elapsed, capture) in attempts {
        staging.append(step, elapsed, &capture)?;
    }
    staging.record.verdict = verdict(&result);
    let report = report(&experiment, &staging.record, &result);
    staging.publish(out, &report)?;
    let assessment = result.map_err(|e| Error::Unresolved(e.to_string()))?;
    Ok(assessment.describe())
}

fn verdict(result: &Result<Assessment, Failure>) -> Verdict {
    result
        .as_ref()
        .map_or(Verdict::Unresolved, Assessment::verdict)
}

fn report(
    experiment: &Experiment,
    record: &Record,
    result: &Result<Assessment, Failure>,
) -> String {
    let description = match result {
        Ok(assessment) => format!("{}\nTool: {}", assessment.describe(), assessment.tool),
        Err(error) => format!("UNRESOLVED — {error}"),
    };
    let render = |detail: &str, build: &str, claim: &str| {
        format!(
            "{detail}\nBuild: {build}\nSubmitted claim: {claim}\n\n\
             Cases and workload: contract.json\n\
             Proposal: submission.json and candidate\n\
             Reference: baseline\n\
             Checks: evaluator and evaluate.sh\n\
             Commands, status and SHA-256 digests: record.json\n\
             Raw output for each attempted step: <step>.stdout and <step>.stderr\n\n{}\n",
            record.limitations
        )
    };
    // Replay compares reports byte for byte. Keep the original v1 rendering
    // whenever it fits, accounting for escaping and the complete diagnostic.
    let full = render(
        &description,
        &record.tho,
        &format!("{:?}", experiment.claim),
    );
    if full.len() <= bundle::FILE_LIMIT {
        return full;
    }

    // Bound each variable part independently so even a huge counterexample
    // leaves room for the outcome, evidence locations and limitations.
    let preview = |text: &str, limit: usize, source: &str| {
        if text.len() <= limit {
            return text.to_owned();
        }
        let prefix = &text[..text.floor_char_boundary(limit)];
        format!("{prefix}… [truncated, see {source}]")
    };
    render(
        &preview(&description, 64 * 1024, "contract.json and raw output"),
        &preview(&record.tho, 4096, "record.json"),
        &claim_preview(&experiment.claim),
    )
}

fn claim_preview(claim: &str) -> String {
    let mut text = String::from("\"");
    for ch in claim.chars() {
        let start = text.len();
        text.extend(ch.escape_debug());
        // Keep the closing quote and never split an escape sequence.
        if text.len() >= 4096 {
            text.truncate(start);
            text.push_str("\"… [truncated, see full claim in submission.json]");
            return text;
        }
    }
    text.push('"');
    text
}

/// Verify and recompute before executing any code. Call only for a bundle
/// whose code the user has explicitly agreed to run on this host.
pub fn replay(bundle: &Path, cancel: &AtomicBool) -> Result<String, Error> {
    let runner = Local::new(cancel, Instant::now() + BUDGET)?;
    replay_with(bundle, |inputs, step| runner.invoke(inputs, step))
}

fn replay_with(
    bundle: &Path,
    mut invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    let Saved {
        experiment,
        record,
        observations,
        report: saved_report,
    } = Saved::open(bundle)?;
    let mut tape = observations.into_iter().peekable();
    let result = assess(&experiment.contract, true, |step| {
        tape.next_if(|(expected, _)| *expected == step)
            .map(|(_, capture)| capture)
    });
    if tape.peek().is_some() || matches!(result, Err(Failure::Missing(_))) {
        return Err(Error::Invalid(
            "inconsistent sequence of observations".into(),
        ));
    }
    if record.verdict != verdict(&result) {
        return Err(Error::Invalid(
            "recorded verdict disagrees with observations".into(),
        ));
    }
    if report(&experiment, &record, &result).as_bytes() != saved_report {
        return Err(Error::Invalid("report.txt disagrees with evidence".into()));
    }
    let recorded = result.map_err(|e| Error::Unresolved(format!("saved run: {e}")))?;
    let fresh = assess(&experiment.contract, false, |step| {
        Some(invoke(&experiment.inputs, step))
    })
    .map_err(|e| Error::Unresolved(format!("replay: {e}")))?;
    if let Some(detail) = recorded.difference(&fresh) {
        return Err(Error::Disagreement(detail));
    }
    Ok(format!(
        "REPLAY AGREES — verified evidence and repeated correctness checks\n{}\nRecorded tool: {}\nReplay tool: {}",
        fresh.describe(),
        recorded.tool,
        fresh.tool
    ))
}
