//! Drive the fixed assessor from a verified prefix. Missing observations are
//! dispatch requests only while there is no outstanding intent.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use serde::Serialize;
use serde_json::json;

use super::bundle::{self, Bundle, Material};
use super::process::{self, Status};
use super::store::{Managed, Publication, Store, now_ms};
use super::{
    Capture, Error, Local, Review, Step,
    investigation::{Finding, synthesis::Skip},
};
use super::{plan::Plan, worker};

/// Continue only trusted frozen code, or finish a pending publication.
pub fn resume(out: &Path, build: &str, cancel: &AtomicBool) -> Result<String, Error> {
    local(None, out, build, cancel)
}

pub(super) fn local(
    submission: Option<(Material, Option<Plan>)>,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let path = process::search_path();
    let checked = submission.is_some();
    let store = foreground(submission, out, build, cancel, || process::context(&path))?;
    run_local(&Mutex::new(store), build, cancel, checked, &path, None)
}

fn foreground(
    submission: Option<(Material, Option<Plan>)>,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
    context: impl FnOnce() -> io::Result<String>,
) -> Result<Store, Error> {
    if let Some(resolved) = submission {
        let store = Store::freeze(|| Ok(resolved), out, build, context, cancel, None)?.open()?;
        #[cfg(test)]
        super::tests::checkpoint("freeze");
        Ok(store)
    } else {
        let store = Store::open(out, false)?;

        if store.journal.managed.is_some() {
            return Err(Error::Invalid(format!(
                "managed run {}. Use tho status with this run ID",
                store.journal.run_id
            )));
        }

        Ok(store)
    }
}

pub(super) fn run_local(
    store: &Mutex<Store>,
    build: &str,
    cancel: &AtomicBool,
    checked: bool,
    path: &std::ffi::OsStr,
    research: Option<(
        &str,
        &super::service::HomeLock,
        &super::definition::ResearchGrant,
    )>,
) -> Result<String, Error> {
    let mut runner = None;
    execute(
        store,
        build,
        cancel,
        checked,
        || process::context(path),
        |guard, phase, deadline| {
            let Some((owner, home, grant)) = research else {
                return phase.without_grant(guard);
            };
            let worker = worker::ReadOnlyWorker {
                store,
                owner,
                home,
                grant,
                path,
                cancel,
                deadline,
            };
            match phase {
                Phase::Research => worker.research(guard),
                Phase::Synthesis => worker.synthesize(guard),
            }
        },
        |store, step, deadline| {
            let local =
                runner.get_or_insert_with(|| Local::in_dir(cancel, deadline, &store.dir, path));
            let local = match local {
                Ok(local) => local,
                Err(e) => return Ok(Capture::stopped(Status::Io(e.to_string()))),
            };

            let inputs = &store.experiment()?.inputs;
            let single = store
                .journal
                .probe(step)?
                .map(|probe| inputs.for_probe(probe))
                .transpose()?;

            let running = match local.start(single.as_ref().unwrap_or(inputs), step) {
                Ok(child) => child,
                Err(status) => return Ok(Capture::stopped(status)),
            };
            drop(store);
            Ok(local.finish(running)?)
        },
    )
}

pub(super) struct Outcome {
    pub review: Review,
    bundle: Bundle,
    sha256: String,
}

pub(super) enum Progress {
    Awaiting,
    Research(Box<Finding>),
    Need(Step, Option<Box<Finding>>),
    Synthesis(Box<Review>),
    Done(Box<Outcome>),
}

fn progress(store: &Store) -> Result<Progress, Error> {
    let journal = &store.journal;
    let Material::Ready(experiment) = &store.material else {
        return Ok(Progress::Awaiting);
    };
    let review = Review::journal(journal, &experiment.inputs.checks.spec)?;

    if review.needs_research() {
        if journal.publication.is_some() {
            return Err(Error::Invalid("publication with pending research".into()));
        }

        let finding = review
            .into_finding()
            .ok_or_else(|| Error::Invalid("missing research observation".into()))?;
        return Ok(Progress::Research(finding));
    }

    if let Some(step) = review.required() {
        if journal.publication.is_some() {
            return Err(Error::Invalid(
                "publication with incomplete evidence".into(),
            ));
        }

        return Ok(Progress::Need(step, review.into_finding()));
    }

    if journal
        .investigation()
        .is_some_and(|spec| spec.format().brief())
        && journal.synthesis.as_ref().is_none_or(|s| !s.settled())
    {
        if journal.publication.is_some() {
            return Err(Error::Invalid(
                "publication before synthesis settled".into(),
            ));
        }

        return Ok(Progress::Synthesis(Box::new(review)));
    }

    finish_evidence(experiment, journal, review)
}

fn finish_evidence(
    experiment: &super::Experiment,
    journal: &super::store::Journal,
    review: Review,
) -> Result<Progress, Error> {
    let mut bundle = Bundle::new(&experiment.inputs, &journal.build, journal.plan.as_ref());

    if journal.assignment().is_some() {
        bundle.include_worker(bundle::WorkerEvidence {
            run_id: journal.run_id.clone(),
            deadline_unix_ms: journal.deadline_ms,
            attempts: journal.worker_attempts.clone(),
            approved_candidate_sha256: journal.approved_candidate_sha256.clone(),
        });
    }

    if let Some(finding) = review.finding() {
        bundle.include_investigation(bundle::InvestigationEvidence {
            run_id: journal.run_id.clone(),
            started_unix_ms: journal.investigation_start()?,
            deadline_unix_ms: journal.deadline_ms,
            approved_plan_id: journal
                .approved_plan_id
                .clone()
                .ok_or(Error::PlanApproval)?,
            closed: journal.closed.clone(),
            research: journal.research.clone(),
            turns: journal.turns.clone(),
            finding: finding.clone(),
            synthesis: journal.synthesis.clone(),
        });
    }

    for c in &journal.completed {
        let admission = review
            .finding()
            .map(|_| (c.intent.id.as_str(), c.intent.started_ms));
        bundle.append(
            c.intent.step,
            c.elapsed_ms,
            &c.capture,
            admission,
            journal.probe(c.intent.step)?,
        );
    }

    // v1 represents a pre-spawn stop as a failed step with empty streams.
    // Keep it distinct from an admitted attempt in the recovery log.
    if review.finding().is_none()
        && let (Some(step), Some(status)) = (review.missing, &journal.closed)
    {
        bundle.append(step, 0, &Capture::stopped(status.clone()), None, None);
    }

    bundle.record.verdict = review.verdict();
    let sha256 = bundle.seal(review.report(experiment, &bundle.record)?)?;

    if journal
        .publication
        .as_ref()
        .is_some_and(|p| p.sha256 != sha256)
    {
        return Err(Error::Invalid("publication identity mismatch".into()));
    }

    Ok(Progress::Done(Box::new(Outcome {
        review,
        bundle,
        sha256,
    })))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Destination {
    Unpublished,
    Prepared,
    Unacknowledged,
    Published,
    Missing,
    Conflict,
}

/// Keep the journal and both derived observations together when a reader
/// has to replace its snapshot.
pub(super) struct Inspection {
    pub store: Store,
    pub progress: Progress,
    pub publication: Destination,
}

impl Inspection {
    pub fn read(store: Store) -> Result<Self, Error> {
        let view = Self::observe(store)?;

        // The owner commits intent before rename. If our first transaction
        // predates intent but we saw the output, a new transaction must see
        // that intent for a legitimate rename. Verify the bytes as usual.
        if view.publication == Destination::Conflict && view.store.journal.publication.is_none() {
            return Self::observe(view.store.reopen_for_inspection()?);
        }

        Ok(view)
    }

    fn observe(store: Store) -> Result<Self, Error> {
        let progress = progress(&store)?;
        let publication = destination(&store, &progress)?;
        Ok(Self {
            store,
            progress,
            publication,
        })
    }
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

pub(super) const UNCERTAIN: &str = "launch possible, completion unknown. The evaluator may still be running. Do not retry or clean up scratch";
pub(super) const INCOMPATIBLE: &str =
    "incompatible execution context. Restore the original tho build, PATH and toolchain";
pub(super) const CONFLICT: &str =
    "conflicting destination. Preserve it and move it aside before resuming";
pub(super) const MISSING: &str = "published destination missing. Restore the original bundle";

/// Inspect one snapshot without executing retained code or repairing state.
pub fn status(out: &Path, build: &str, json: bool) -> Result<String, Error> {
    let inspection = Inspection::read(Store::open(out, true)?)?;
    let store = &inspection.store;
    let journal = &store.journal;

    if journal.assignment().is_some() || journal.investigation().is_some() {
        return super::service::managed_status(inspection, json);
    }

    let publication = inspection.publication;
    let expired = now_ms()? >= journal.deadline_ms;

    let (next, result) = match &inspection.progress {
        Progress::Awaiting | Progress::Research(_) | Progress::Synthesis(_) => {
            return Err(Error::Invalid("missing assignment".into()));
        }
        Progress::Need(step, _) => (Some(*step), None),
        Progress::Done(outcome) => (None, Some(outcome.review.verdict())),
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
    } else if journal.managed.is_some() {
        "inspect and control this managed run by ID"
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
        let mut snapshot = json!({
            "run_id": journal.run_id, "deadline_unix_ms": journal.deadline_ms, "expired": expired,
            "owner_active": store.active, "completed": completed, "outstanding": journal.pending,
            "closed": journal.closed, "required": next, "result": result, "publication": publication, "next_action": action
        });

        if let Some(id) = journal.plan_id() {
            snapshot["plan_id"] = id.into();
        }

        return Ok(snapshot.to_string());
    }

    let mut lines = vec![
        format!("Run          {}", journal.run_id),
        format!(
            "Deadline     {} Unix ms{}",
            journal.deadline_ms,
            if expired { " (expired)" } else { "" }
        ),
    ];

    if let Some(id) = journal.plan_id() {
        lines.push(format!("Plan ID      {id}"));
    }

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

#[cfg(test)]
pub(super) fn drive(
    submission: Option<&Path>,
    out: &Path,
    build: &str,
    cancel: &AtomicBool,
    context: impl Fn() -> io::Result<String>,
    mut invoke: impl FnMut(&super::Inputs, Step, &Path, Instant) -> Capture,
) -> Result<String, Error> {
    let resolved = submission
        .map(|path| super::Source::File(path.to_owned()).resolve(&process::search_path()))
        .transpose()?;
    let store = foreground(resolved, out, build, cancel, &context)?;
    execute(
        &Mutex::new(store),
        build,
        cancel,
        submission.is_some(),
        context,
        |_, _, _| Err(Error::ResearchApproval),
        |store, step, deadline| {
            Ok(invoke(
                &store.experiment()?.inputs,
                step,
                &store.dir,
                deadline,
            ))
        },
    )
}

pub(super) fn lock(store: &Mutex<Store>) -> Result<MutexGuard<'_, Store>, Error> {
    store
        .lock()
        .map_err(|_| Error::Invalid("execution owner failed. Inspect the recovery journal".into()))
}

pub(super) enum Phase {
    Research,
    Synthesis,
}

impl Phase {
    fn without_grant(self, mut guard: MutexGuard<'_, Store>) -> Result<(), Error> {
        match self {
            // A local-only resume can finish the selected pair. A new
            // research turn needs fresh authority, a brief can be omitted.
            Self::Research => {
                guard.journal.managed = Some(Managed::Paused);
                guard.save()
            }
            Self::Synthesis => guard.skip_synthesis(Skip::LocalOnly),
        }
    }
}

pub(super) enum Next {
    Done(String),
    Paused,
    Generate,
    Run(Work),
}

pub(super) enum Work {
    Worker(Phase),
    Local(Step),
}

// Startup and expiry use this same path without authority to invoke a tool.
// A committed result always takes precedence over a later control request.
pub(super) fn advance(store: &mut Store, cancel: bool) -> Result<Next, Error> {
    if store.journal.managed.is_some() {
        store.verify_owner()?;
    }

    loop {
        let progress = progress(store)?;

        if store.journal.worker_outstanding() {
            return Err(Error::Invalid(worker::UNCERTAIN.into()));
        }

        if store.journal.worker_failed() {
            return Err(Error::Unresolved(
                "worker stopped without a candidate. Inspect status by ID".into(),
            ));
        }

        if let Some(intent) = &store.journal.pending {
            return Err(Error::Invalid(format!(
                "blocked at {} (attempt {}): {UNCERTAIN}",
                intent.step.name(),
                intent.id
            )));
        }

        let publication = destination(store, &progress)?;

        match publication {
            Destination::Conflict => return Err(Error::Invalid(CONFLICT.into())),
            Destination::Missing => return Err(Error::Invalid(MISSING.into())),
            _ => {}
        }

        let next = match progress {
            Progress::Done(outcome) => {
                return publish(store, *outcome, publication).map(Next::Done);
            }
            Progress::Awaiting => Next::Generate,
            Progress::Research(_) => Next::Run(Work::Worker(Phase::Research)),
            Progress::Synthesis(review) if store.journal.synthesis.is_none() => {
                store.record_finding(&review)?;
                #[cfg(test)]
                super::tests::checkpoint("synthesis-ready");
                continue;
            }
            Progress::Synthesis(_) => Next::Run(Work::Worker(Phase::Synthesis)),
            Progress::Need(step, _) => Next::Run(Work::Local(step)),
        };
        let cancelled = cancel || store.journal.managed == Some(Managed::Cancelled);

        if cancelled || store.remaining()?.is_zero() {
            close_remaining(store, cancelled)?;
            continue;
        }

        if store.journal.managed == Some(Managed::Paused) {
            return Ok(Next::Paused);
        }

        return Ok(next);
    }
}

fn close_remaining(store: &mut Store, cancelled: bool) -> Result<(), Error> {
    if store.journal.synthesis_ready() {
        return store.skip_synthesis(if cancelled {
            Skip::Cancelled
        } else {
            Skip::Expired
        });
    }

    store.journal.closed = Some(if cancelled {
        Status::Cancelled
    } else {
        Status::Timeout
    });
    store.save()?;
    #[cfg(test)]
    super::tests::checkpoint("closed");
    Ok(())
}

pub(super) fn check_context(
    store: &Store,
    build: &str,
    context: impl FnOnce() -> io::Result<String>,
) -> Result<(), Error> {
    if build != store.journal.build || !context().is_ok_and(|id| id == store.journal.context) {
        return Err(Error::Invalid(INCOMPATIBLE.into()));
    }

    Ok(())
}

fn execute(
    owner: &Mutex<Store>,
    build: &str,
    cancel: &AtomicBool,
    mut checked: bool,
    context: impl Fn() -> io::Result<String>,
    mut worker: impl FnMut(MutexGuard<'_, Store>, Phase, Instant) -> Result<(), Error>,
    mut invoke: impl FnMut(MutexGuard<'_, Store>, Step, Instant) -> Result<Capture, Error>,
) -> Result<String, Error> {
    loop {
        let mut store = lock(owner)?;

        let work = match advance(&mut store, cancel.load(Ordering::Relaxed))? {
            Next::Generate => {
                return Err(Error::Invalid(
                    "worker dispatch requires a managed owner".into(),
                ));
            }
            Next::Done(result) => return Ok(result),
            Next::Paused => {
                drop(store);
                #[cfg(test)]
                super::tests::checkpoint("paused");
                return Ok("paused".into());
            }
            Next::Run(work) => work,
        };

        if !checked {
            check_context(&store, build, &context)?;
            checked = true;
            continue;
        }

        let deadline = Instant::now() + store.remaining()?;

        if Instant::now() >= deadline {
            continue;
        }

        let step = match work {
            Work::Local(step) => step,
            Work::Worker(phase) => match worker(store, phase, deadline) {
                Ok(()) | Err(Error::DeadlineExpired) => continue,
                Err(e) => return Err(e),
            },
        };

        let id = match store.begin(step) {
            // A tick between the budget check and the intent belongs to
            // the pre-admission closure path in advance.
            Err(Error::DeadlineExpired) => continue,
            result => result?,
        };

        #[cfg(test)]
        super::tests::checkpoint("intent");

        #[cfg(test)]
        if step == Step::FollowUpBaseline {
            super::tests::checkpoint("follow-up-intent");
        }

        let start = Instant::now();
        let capture = invoke(store, step, deadline)?;
        lock(owner)?.complete(&id, start.elapsed(), capture)?;

        #[cfg(test)]
        if step == Step::Candidate && lock(owner)?.journal.selection.is_some() {
            super::tests::checkpoint("selected");
        }

        #[cfg(test)]
        super::tests::checkpoint(step.name());
    }
}

fn publish(store: &mut Store, outcome: Outcome, publication: Destination) -> Result<String, Error> {
    if store.journal.publication.is_none() {
        store.journal.publication = Some(Publication {
            sha256: outcome.sha256,
            acknowledged: false,
            prepared_ms: store.journal.managed.map(|_| now_ms()).transpose()?,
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

    let mut description = outcome.review.describe();

    if outcome.review.failure().is_some() {
        return Err(Error::Unresolved(description));
    }

    if let Some(id) = store.journal.plan_id() {
        description.push_str(&format!("\nPlan ID      {id}"));
    }

    Ok(description)
}
