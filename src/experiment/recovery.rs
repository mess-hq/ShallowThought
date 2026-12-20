//! Drive the fixed assessor from a verified prefix. Missing observations are
//! dispatch requests only while there is no outstanding intent.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::Serialize;
use serde_json::json;

use super::bundle::{self, Bundle};
use super::process::{self, Status};
use super::store::{Publication, Store, now_ms};
use super::{Assessment, Capture, Error, Failure, Inputs, Local, Step, assess, report, verdict};

/// Continue only trusted frozen code, or finish a pending publication.
pub fn resume(out: &Path, build: &str, cancel: &AtomicBool) -> Result<String, Error> {
    local(None, out, build, cancel)
}

pub(super) fn local(
    submission: Option<&Path>,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let mut runner = None;
    let path = process::search_path();
    drive(
        submission,
        out,
        build,
        cancel,
        || process::context(&path),
        |inputs, step, dir, deadline| {
            let local = runner.get_or_insert_with(|| Local::in_dir(cancel, deadline, dir, &path));
            match local {
                Ok(local) => local.invoke(inputs, step),
                Err(e) => stopped(Status::Io(e.to_string())),
            }
        },
    )
}

fn stopped(status: Status) -> Capture {
    Capture {
        status,
        stdout: vec![],
        stderr: vec![],
    }
}

struct Outcome {
    result: Result<Assessment, Failure>,
    bundle: Bundle,
    sha256: String,
}

enum Progress {
    Need(Step),
    Done(Box<Outcome>),
}

fn progress(store: &Store) -> Result<Progress, Error> {
    let journal = &store.journal;
    let mut ids = BTreeSet::new();
    for intent in journal
        .completed
        .iter()
        .map(|c| &c.intent)
        .chain(&journal.pending)
    {
        if intent.command != intent.step.command() || !ids.insert(&intent.id) {
            return Err(Error::Invalid(
                "invalid command or duplicate attempt".into(),
            ));
        }
    }
    let mut tape = journal.completed.iter().peekable();
    let mut missing = None;
    let result = assess(&store.experiment.contract, true, |step| {
        if let Some(c) = tape.next_if(|c| c.intent.step == step) {
            return Some(c.capture.clone());
        }
        missing = Some(step);
        journal.closed.clone().map(stopped)
    });
    if tape.next().is_some()
        || journal
            .pending
            .as_ref()
            .is_some_and(|p| missing != Some(p.step))
        || (journal.closed.is_some()
            && (missing.is_none()
                || journal.pending.is_some()
                || !matches!(journal.closed, Some(Status::Timeout | Status::Cancelled))))
    {
        return Err(Error::Invalid("inconsistent recovery prefix".into()));
    }
    if let (Some(step), None) = (missing, &journal.closed) {
        if journal.publication.is_some() {
            return Err(Error::Invalid(
                "publication with incomplete evidence".into(),
            ));
        }
        return Ok(Progress::Need(step));
    }
    let mut bundle = Bundle::new(&store.experiment.inputs, &journal.build);
    for c in &journal.completed {
        bundle.append(c.intent.step, c.elapsed_ms, &c.capture);
    }
    // v1 represents a pre-spawn stop as a failed step with empty streams.
    // Keep it distinct from an admitted attempt in the recovery log.
    if let (Some(step), Some(status)) = (missing, &journal.closed) {
        bundle.append(step, 0, &stopped(status.clone()));
    }
    bundle.record.verdict = verdict(&result);
    let sha256 = bundle.seal(report(&store.experiment, &bundle.record, &result))?;
    if journal
        .publication
        .as_ref()
        .is_some_and(|p| p.sha256 != sha256)
    {
        return Err(Error::Invalid("publication identity mismatch".into()));
    }
    Ok(Progress::Done(Box::new(Outcome {
        result,
        bundle,
        sha256,
    })))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Destination {
    Unpublished,
    Prepared,
    Unacknowledged,
    Published,
    Missing,
    Conflict,
}

fn destination(store: &Store, progress: &Progress) -> Result<Destination, Error> {
    use Destination::*;
    let intent = &store.journal.publication;
    match store.out.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(match intent {
            None => Unpublished,
            Some(p) if p.acknowledged => Missing,
            Some(_) => Prepared,
        }),
        Err(e) => Err(e.into()),
        Ok(_) => match (intent, progress) {
            (Some(p), Progress::Done(outcome))
                if outcome.bundle.matches(&store.out).unwrap_or(false) =>
            {
                Ok(if p.acknowledged {
                    Published
                } else {
                    Unacknowledged
                })
            }
            _ => Ok(Conflict),
        },
    }
}

const UNCERTAIN: &str = "launch possible, completion unknown. The evaluator may still be running. Do not retry or clean up scratch";
const INCOMPATIBLE: &str =
    "incompatible execution context. Restore the original tho build, PATH and toolchain";
const CONFLICT: &str = "conflicting destination. Preserve it and move it aside before resuming";
const MISSING: &str = "published destination missing. Restore the original bundle";

/// Inspect one snapshot without executing retained code or repairing state.
pub fn status(out: &Path, build: &str, json: bool) -> Result<String, Error> {
    let store = Store::open(out, true)?;
    let journal = &store.journal;
    let progress = progress(&store)?;
    let publication = destination(&store, &progress)?;
    let expired = now_ms()? >= journal.deadline_ms;
    let (next, result) = match &progress {
        Progress::Need(step) => (Some(*step), None),
        Progress::Done(outcome) => (None, Some(verdict(&outcome.result))),
    };
    let action = if store.active {
        "wait for the active owner"
    } else if journal.pending.is_some() {
        UNCERTAIN
    } else if publication == Destination::Conflict {
        CONFLICT
    } else if publication == Destination::Missing {
        MISSING
    } else if publication == Destination::Published {
        "no action required"
    } else if next.is_none() {
        "resume to finish publication"
    } else if expired {
        "deadline expired. Resume to record an unresolved evaluation"
    } else if build != journal.build
        || !process::context(&process::search_path()).is_ok_and(|id| id == journal.context)
    {
        INCOMPATIBLE
    } else {
        "resume --trust-local to continue"
    };
    if json {
        let completed: Vec<_> = journal.completed.iter().map(|c| json!({
            "step": c.intent.step, "id": c.intent.id, "status": c.capture.status, "elapsed_ms": c.elapsed_ms
        })).collect();
        return Ok(json!({
            "run_id": journal.run_id, "deadline_unix_ms": journal.deadline_ms, "expired": expired,
            "owner_active": store.active, "completed": completed, "outstanding": journal.pending,
            "closed": journal.closed, "required": next, "result": result, "publication": publication, "next_action": action
        }).to_string());
    }
    let mut lines = vec![
        format!("Run          {}", journal.run_id),
        format!(
            "Deadline     {} Unix ms{}",
            journal.deadline_ms,
            if expired { " (expired)" } else { "" }
        ),
    ];
    for c in &journal.completed {
        lines.push(format!(
            "Completed    {:14} {} ({} ms)",
            c.intent.step.name(),
            c.capture.status,
            c.elapsed_ms
        ));
    }
    if let Some(p) = &journal.pending {
        lines.push(format!("Outstanding  {} (attempt {})", p.step.name(), p.id));
    } else if let Some(step) = next {
        lines.push(format!("Required     {}", step.name()));
    }
    if let Some(reason) = &journal.closed {
        lines.push(format!("Closed       {reason}"));
    }
    let label = match result {
        Some(super::Verdict::Passed) => "passed",
        Some(super::Verdict::Rejected) => "rejected",
        Some(super::Verdict::Unresolved) => "unresolved",
        None if store.active => "in progress",
        None => "interrupted",
    };
    lines.push(format!("Result       {label}"));
    lines.push(format!("Publication  {publication:?}"));
    lines.push(format!("Next action  {action}"));
    Ok(lines.join("\n"))
}

pub(super) fn drive(
    submission: Option<&Path>,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
    context: impl Fn() -> io::Result<String>,
    mut invoke: impl FnMut(&Inputs, Step, &Path, Instant) -> Capture,
) -> Result<String, Error> {
    let mut store = if let Some(path) = submission {
        let store = Store::create(path, out, build, &context, cancel)?;
        #[cfg(test)]
        super::tests::checkpoint("freeze");
        store
    } else {
        Store::open(out, false)?
    };
    let mut checked = submission.is_some();
    loop {
        let progress = progress(&store)?;
        if let Some(intent) = &store.journal.pending {
            return Err(Error::Invalid(format!(
                "blocked at {} (attempt {}): {UNCERTAIN}",
                intent.step.name(),
                intent.id
            )));
        }
        let publication = destination(&store, &progress)?;
        match publication {
            Destination::Conflict => return Err(Error::Invalid(CONFLICT.into())),
            Destination::Missing => return Err(Error::Invalid(MISSING.into())),
            _ => {}
        }
        let step = match progress {
            Progress::Done(outcome) => return publish(&mut store, *outcome, publication),
            Progress::Need(step) => step,
        };
        let deadline = Instant::now() + store.remaining()?;
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            store.journal.closed = Some(if cancel.load(Ordering::Relaxed) {
                Status::Cancelled
            } else {
                Status::Timeout
            });
            store.save()?;
            #[cfg(test)]
            super::tests::checkpoint("closed");
            continue;
        }
        if !checked {
            if build != store.journal.build
                || !context().is_ok_and(|id| id == store.journal.context)
            {
                return Err(Error::Invalid(INCOMPATIBLE.into()));
            }
            checked = true;
            continue;
        }
        let id = store.begin(step)?;
        #[cfg(test)]
        super::tests::checkpoint("intent");
        let start = Instant::now();
        let capture = invoke(&store.experiment.inputs, step, &store.dir, deadline);
        store.complete(&id, start.elapsed(), capture)?;
        #[cfg(test)]
        super::tests::checkpoint(step.name());
    }
}

fn publish(store: &mut Store, outcome: Outcome, publication: Destination) -> Result<String, Error> {
    if store.journal.publication.is_none() {
        store.journal.publication = Some(Publication {
            sha256: outcome.sha256,
            acknowledged: false,
        });
        store.save()?;
        #[cfg(test)]
        super::tests::checkpoint("prepared");
    }
    if matches!(
        publication,
        Destination::Unpublished | Destination::Prepared
    ) {
        bundle::check_destination(&store.out)?;
        outcome.bundle.publish(&store.dir, &store.out)?;
        #[cfg(test)]
        super::tests::checkpoint("rename");
    }
    if let Some(intent) = &mut store.journal.publication
        && !intent.acknowledged
    {
        intent.acknowledged = true;
        store.save()?;
    }
    Ok(outcome
        .result
        .map_err(|e| Error::Unresolved(e.to_string()))?
        .describe())
}
