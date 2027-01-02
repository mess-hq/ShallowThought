//! Run a single trusted local experiment or reproduce its correctness checks.
//! Replay requires the caller to trust the retained code. Checksums detect
//! corruption, but cannot establish the origin of a bundle.

mod bundle;
mod controls;
pub(crate) mod definition;
pub mod desktop;
pub(crate) mod escape;
mod evaluate;
mod execution;
mod investigation;
mod plan;
mod planning;
pub use planning::questions;
mod process;
pub(crate) use process::go::boundary_operation;
mod recovery;
mod review;
mod reviewed_controls;
pub(crate) mod service;
pub(crate) mod session;
mod store;
mod unique;
mod verification;
pub(crate) mod worker;

pub use recovery::{resume, status};
pub use verification::verify;
pub(crate) use verification::{VerifyView, verify_as};
#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "../../examples/evaluator-controls/mod.rs"]
mod evaluator_controls;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use bundle::{Experiment, Inputs, Record, Saved};
use definition::Source;
use evaluate::{Assessment, Failure, Step, Verdict, assess};
use process::{Capture, Local};
use review::Review;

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
    #[error("resume with a provider grant or --candidate-sha256 requires a managed run ID")]
    ManagedIdRequired,
    #[error(
        "--project, --environment and provider grants require a campaign name. Omit them and --approve-plan for a JSON path"
    )]
    CampaignOptionsOnFile,
    #[error("review 'tho plan' and supply --approve-plan with the matching investigation plan ID")]
    PlanApproval,
    #[error(
        "only research campaigns combine --approve-plan with --allow-provider <provider> and the matching environment"
    )]
    ResearchApproval,
    #[error("--allow-provider {0} requires a matching {1} environment")]
    ResearchMismatch(&'static str, &'static str),
    #[error(
        "this research plan requires --approve-plan and --allow-provider {0} with the matching environment"
    )]
    ResearchGrantRequired(&'static str),
    #[error(
        "no environment selects a provider. Configure environment.toml in ~/.tho (or THO_HOME) or use --environment FILE"
    )]
    EnvironmentRequired,
    #[error("--approve-plan requires a campaign with an investigation")]
    UnexpectedPlanApproval,
    #[error("investigation deadline expired before admission")]
    DeadlineExpired,
    #[error("{0}")]
    PlanningReceiptUnconfirmed(&'static str),
    #[error("use a nonempty review message of at most 4096 bytes without hidden controls")]
    InvalidReviewMessage,
    #[error(
        "review inputs exceed 192 KiB. Nothing was dropped. Edit the draft and request a fresh proposal"
    )]
    ReviewInputTooLarge,
    #[error("This draft changed elsewhere. Copy your edit before reopening the saved question.")]
    DraftConflict,
    #[error(
        "This question now has context or a review preference from another client. The desktop only starts standalone questions. The saved draft is read-only here."
    )]
    DraftScopeChanged,
    #[error(
        "Another client already requested planning for this draft ({0}). Check that history in tho. This window will not submit another request."
    )]
    DraftAlreadyPlanned(String),
    #[error(
        "ambiguous submission {campaign}. Use ./{campaign} for the file or --project {} for the campaign",
        project.display()
    )]
    AmbiguousSubmission {
        campaign: String,
        project: std::path::PathBuf,
    },
    #[error("{0}")]
    Invalid(String),
    #[error("could not acquire exclusive access. Resume after inspection finishes")]
    Inspecting,
    #[error("invalid JSON: {}", escape::diagnostic(&.0.to_string(), 500))]
    Json(#[from] serde_json::Error),
    #[error("experiment I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("recovery database: {0}")]
    Database(#[from] rusqlite::Error),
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
    run_source(Source::File(submission.to_owned()), out, build, cancel)
}

pub(crate) fn run_source(
    submission: Source,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let (material, plan) = submission.resolve(&process::search_path())?;

    if matches!(material, bundle::Material::Awaiting(_))
        || plan
            .as_ref()
            .is_some_and(|p| p.effective.investigation.is_some())
    {
        // Even a waiting script must share the managed execution slot.
        return service::foreground(submission, out, material.identity(plan.as_ref())?, cancel);
    }

    recovery::local(Some((material, plan)), out, build, cancel)
}

#[cfg(test)]
fn run_with(
    submission: &Path,
    out: &Path,
    build: &str,
    mut invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    recovery::drive(
        Some(submission),
        out,
        build,
        &AtomicBool::new(false),
        || Ok("test".into()),
        |inputs, step, _, _| invoke(inputs, step),
    )
}

fn fixed_report(
    experiment: &Experiment,
    record: &Record,
    result: &Result<Assessment, Failure>,
) -> String {
    let description = match result {
        Ok(assessment) => format!("{}\nTool: {}", assessment.describe(), assessment.tool),
        Err(error) => format!("UNRESOLVED — {error}"),
    };
    let mut plan = record.plan.as_ref().map_or_else(String::new, |p| {
        format!(
            "Plan ID: {}\nCampaign: {} / {} (evaluator {}, budget {} s)\n",
            p.plan_id,
            p.effective.project,
            p.effective.campaign,
            p.effective.evaluator,
            p.effective.budget_seconds
        )
    });

    if let Some(evidence) = &record.worker
        && let Some(assignment) = record
            .plan
            .as_ref()
            .and_then(|p| p.effective.assignment.as_ref())
    {
        plan.push_str(&format!(
            "Run {} (deadline {} Unix ms)\nQuestion {:?}\nSource {}\n",
            evidence.run_id, evidence.deadline_unix_ms, assignment.question, assignment.revision
        ));

        if let Some(requirements) = &assignment.requirements {
            plan.push_str(&format!("Requirements {requirements:?}\n"));
        }

        if let Some(live) = assignment.runtime.live() {
            plan.push_str(&format!("{} CLI {} (operator declared), {}, requested model {}{}\nLocal execution approval {}\n",
                live.provider.info().label, live.cli_version, live.provider.info().controls, live.model, live.reported(), evidence.approved_candidate_sha256.as_deref().unwrap_or("not granted")));
        } else {
            plan.push_str(&format!("Scripted worker {}\n", assignment.runtime.name()));
        }

        for attempt in &evidence.attempts {
            if let Some(done) = &attempt.completion {
                plan.push_str(&format!(
                    "Attempt {} (owner {:?}, {} ms) {}\n",
                    attempt.id,
                    attempt.owner,
                    done.elapsed_ms,
                    done.disposition.explanation()
                ));

                if assignment.runtime.live().is_some() {
                    plan.push_str(&format!(
                        "Observed model {}, termination {}\nToken usage {}\n",
                        attempt
                            .observation
                            .observed_model
                            .as_deref()
                            .unwrap_or("unknown"),
                        done.status,
                        worker::Usage::describe(attempt.observation.usage)
                    ));

                    if assignment.runtime.evidence_version() >= 5 {
                        plan.push_str(&format!(
                            "CLI estimate (USD) {}, billed charges unknown\n",
                            attempt.observation.cost()
                        ));
                    }
                }
            }
        }

        plan.push_str(&format!(
            "Candidate SHA-256 {}\n",
            bundle::digest(&experiment.inputs.candidate)
        ));
    }

    let label = if record.worker.is_some() {
        "Worker claim"
    } else {
        "Submitted claim:"
    };

    let render = |detail: &str, build: &str, claim: &str| {
        format!(
            "{detail}\nBuild: {build}\n{plan}{label} {claim}\n\n\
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
    let start = Instant::now();
    let saved = Saved::open(bundle)?;
    let budget = plan::budget(saved.record.plan.as_ref());
    let mut runner = Local::new(cancel, start + budget)?;
    replay_saved(saved, |inputs, step| runner.invoke(inputs, step))
}

#[cfg(test)]
fn replay_with(
    bundle: &Path,
    invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    replay_saved(Saved::open(bundle)?, invoke)
}

fn replay_saved(
    saved: Saved,
    mut invoke: impl FnMut(&Inputs, Step) -> Capture,
) -> Result<String, Error> {
    let review = Review::saved(&saved)?;
    let experiment = saved.experiment;
    let unresolved = |e| Error::Unresolved(format!("saved run: {e}"));

    let recorded = match review.outcome {
        review::Outcome::Fixed(result) => result.map_err(unresolved)?,
        review::Outcome::Investigation { tool, finding } => {
            let recorded_tool = tool.map_err(unresolved)?;
            let fresh_tool = investigation::repeat(&experiment.inputs, &finding, invoke)?;
            return Ok(format!(
                "REPLAY AGREES — verified decision and repeated correctness checks\n{}\nRecorded tool: {recorded_tool}\nReplay tool: {fresh_tool}",
                finding.describe()
            ));
        }
    };

    let fresh = assess(
        &experiment.inputs.checks.spec,
        evaluate::Evaluation::Correctness,
        |step| Some(invoke(&experiment.inputs, step)),
    )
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
