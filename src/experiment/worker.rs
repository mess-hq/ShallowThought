//! Only the owner can turn a successful terminal event and a settled
//! workspace into an evaluator submission.

mod claude;
mod codex;
mod live;
mod provider;
mod research;
mod scripted;

use live::Proposal;
pub(super) use live::{Observation, Usage};
pub(super) use provider::{
    Installation, Operator, Options, Policy, Profile, Research, Runtime, Setting, authorize,
};
use provider::{Invocation, Task};
pub(crate) use provider::{Launch, Provider};
pub(super) use research::{ReadOnlyWorker, Reply as ReadOnlyReply, Workspace as ReadOnlyWorkspace};
pub(crate) use scripted::scripted_worker;

use serde::{Deserialize, Serialize};

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use super::bundle::{self, FILE_LIMIT, Material, Submission, digest};
use super::process::{Capture, LIMIT, Local, Status};
use super::store::Store;
use super::{Error, recovery};

pub(super) const MAX_ATTEMPTS: usize = 2;
pub(super) const EVENT_LIMIT: usize = 4096;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Assignment {
    pub question: String,
    // Absence preserves the original prompt and serialized plan identity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requirements: Option<String>,
    pub revision: String,
    pub output: String,
    #[serde(flatten)]
    pub runtime: Runtime,
    pub max_attempts: usize,
    pub max_source_bytes: usize,
    pub max_candidate_bytes: usize,
    pub max_event_bytes: usize,
}

impl Assignment {
    pub fn valid(&self) -> bool {
        !self.question.trim().is_empty()
            && self.question.len() <= 4096
            && self.requirements.as_deref().is_none_or(|text| {
                self.runtime.live().is_some()
                    && !text.trim().is_empty()
                    && text.len() <= 4096
                    && reviewable(text)
            })
            && matches!(self.revision.len(), 40 | 64)
            && self
                .revision
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.output == "candidate.go"
            && self.max_attempts == self.runtime.attempts()
            && self.runtime.valid()
            && self.max_source_bytes == LIMIT
            && self.max_candidate_bytes == FILE_LIMIT
            && self.max_event_bytes == EVENT_LIMIT
    }
}

pub(super) const UNCERTAIN: &str = "worker launch possible, cleanup unconfirmed. Preserve the workspace and account for the process group. Do not retry";

// There is one charge per admitted attempt, even when no response arrives.
// Only a settled, explicitly retryable first response permits a second charge.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    pub id: String,
    pub owner: String,
    pub started_ms: u64,
    #[serde(flatten)]
    pub observation: Observation,
    pub completion: Option<Completion>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Completion {
    pub elapsed_ms: u64,
    pub status: Status,
    pub stdout: Stream,
    pub stderr: Stream,
    pub disposition: Disposition,
}

// Keep valid terminal events directly readable, and retain non-UTF-8
// diagnostics losslessly instead of replacing bytes during recovery.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum Stream {
    Text(String),
    Bytes(Vec<u8>),
}

impl From<Vec<u8>> for Stream {
    fn from(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Self::Text(text),
            Err(error) => Self::Bytes(error.into_bytes()),
        }
    }
}

impl Stream {
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Disposition {
    Accepted,
    Retryable,
    Quota,
    Unauthenticated,
    Refused,
    Failed(String),
}

impl Disposition {
    pub fn explanation(&self) -> &str {
        match self {
            Self::Accepted => "candidate accepted for independent evaluation",
            Self::Retryable => "confirmed retryable worker failure",
            Self::Quota => "worker quota exhausted",
            Self::Unauthenticated => "worker authentication missing",
            Self::Refused => "worker refused",
            Self::Failed(reason) => reason,
        }
    }

    pub fn after_failure(&self) -> &'static str {
        match self {
            Self::Quota => "check the budget before a new submission",
            Self::Unauthenticated => "check operator configuration before a new submission",
            Self::Refused => "review the assignment before a new submission",
            Self::Retryable => {
                "attempt limit reached. Review both attempts before a new submission"
            }
            _ => "inspect the worker failure before a new submission",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dispatch {
    assignment_id: String,
    attempt_id: String,
    assignment: Assignment,
    baseline_sha256: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    assignment_id: String,
    attempt_id: String,
    result: Response,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Response {
    Completed {
        claim: String,
        candidate_sha256: String,
    },
    // With internally tagged unit variants serde would silently accept
    // extra fields, including on the only event that can enable a retry.
    Retryable {},
    Quota {},
    Unauthenticated {},
    Refused {},
}

fn failure(message: &str) -> Disposition {
    Disposition::Failed(message.into())
}

fn event(
    status: &Status,
    stdout: &[u8],
    assignment_id: &str,
    attempt_id: &str,
) -> Result<Response, Disposition> {
    if *status != Status::Exit(0) {
        return Err(failure(&format!("worker {status}")));
    }

    let invalid = || failure("missing or invalid worker terminal event");

    if stdout.len() > EVENT_LIMIT || !stdout.starts_with(b"{") {
        return Err(invalid());
    }

    let event: Event = serde_json::from_slice(stdout).map_err(|_| invalid())?;

    if event.assignment_id != assignment_id || event.attempt_id != attempt_id {
        return Err(failure(
            "worker terminal event belongs to another assignment or attempt",
        ));
    }

    Ok(event.result)
}

fn regular(dir: &Path, name: &str, limit: usize) -> Result<Vec<u8>, Disposition> {
    let path = dir.join(name);

    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.nlink() == 1)
    {
        return Err(failure("missing or linked worker file"));
    }

    bundle::read(&path, limit).map_err(|_| failure("unreadable or oversized worker file"))
}

// Approval binds local execution to these exact bytes, so a reviewer must
// see what the compiler reads. Terminals act on control characters, and
// editors reorder or hide bidirectional and zero-width formatting. Go
// accepts all of them in comments and strings. A Go source file needs only
// tab and newline.
pub(super) fn reviewable(source: &str) -> bool {
    !source.chars().any(|c| {
        (c.is_control() && !matches!(c, '\t' | '\n'))
            || matches!(
                c,
                '\u{00AD}'
                    | '\u{061C}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            )
    })
}

pub(super) struct Answer {
    pub submission: Vec<u8>,
    pub candidate: Vec<u8>,
}

fn submission(claim: String, output: &str) -> Result<Vec<u8>, Disposition> {
    if claim.trim().is_empty() {
        return Err(failure("empty worker claim"));
    }

    serde_json::to_vec(&Submission {
        candidate: output.into(),
        claim,
    })
    .map_err(|_| failure("invalid worker claim"))
}

impl Dispatch {
    fn validate(&self, dir: &Path, capture: &Capture) -> Result<Answer, Disposition> {
        let response = event(
            &capture.status,
            &capture.stdout,
            &self.assignment_id,
            &self.attempt_id,
        )?;
        let invalid = || failure("worker changed forbidden files");

        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(invalid());
        }

        let mut allowed = vec!["assignment.json", "baseline.go"];

        if matches!(response, Response::Completed { .. }) {
            allowed.push(&self.assignment.output);
        }

        for entry in fs::read_dir(dir).map_err(|_| invalid())? {
            let name = entry.map_err(|_| invalid())?.file_name();
            if !allowed.iter().any(|file| name == *file) {
                return Err(invalid());
            }
        }

        if regular(dir, "assignment.json", LIMIT)?
            != serde_json::to_vec(self).map_err(|_| invalid())?
            || digest(&regular(
                dir,
                "baseline.go",
                self.assignment.max_source_bytes,
            )?) != self.baseline_sha256
        {
            return Err(invalid());
        }

        match response {
            Response::Completed {
                claim,
                candidate_sha256,
            } => {
                let candidate = regular(
                    dir,
                    &self.assignment.output,
                    self.assignment.max_candidate_bytes,
                )?;
                // Check the fixture's file format. Compilation and behavior
                // are exclusively the independent evaluator's responsibility.
                let valid_source = std::str::from_utf8(&candidate).is_ok_and(|s| {
                    !s.contains('\0')
                        && s.trim_start()
                            .split_once('\n')
                            .is_some_and(|(package, body)| {
                                package.trim_end() == "package main" && !body.trim().is_empty()
                            })
                });

                if digest(&candidate) != candidate_sha256 || !valid_source {
                    return Err(failure("invalid candidate bytes or digest"));
                }

                if !std::str::from_utf8(&candidate).is_ok_and(reviewable) {
                    return Err(failure(
                        "candidate contains control or invisible characters that can hide code from review",
                    ));
                }

                Ok(Answer {
                    submission: submission(claim, &self.assignment.output)?,
                    candidate,
                })
            }
            Response::Retryable {} => Err(Disposition::Retryable),
            Response::Quota {} => Err(Disposition::Quota),
            Response::Unauthenticated {} => Err(Disposition::Unauthenticated),
            Response::Refused {} => Err(Disposition::Refused),
        }
    }
}

impl Attempt {
    pub fn disposition(&self) -> Option<&Disposition> {
        self.completion.as_ref().map(|done| &done.disposition)
    }
}

pub(super) fn accepted(attempts: &[Attempt]) -> bool {
    attempts.last().and_then(Attempt::disposition) == Some(&Disposition::Accepted)
}

// Check the same worker evidence in the journal and in portable bundles.
// The success claim only supplies submission metadata, never an observation.
pub(super) fn verify(
    attempts: &[Attempt],
    plan: &super::plan::Plan,
    deadline_ms: u64,
    hashes: &std::collections::BTreeMap<String, String>,
) -> Result<(), Error> {
    let invalid = || Error::Invalid("inconsistent worker evidence".into());
    let task = plan.effective.assignment.as_ref().ok_or_else(invalid)?;

    if attempts.len() > task.max_attempts || !hashes.contains_key("baseline") {
        return Err(invalid());
    }

    let mut earliest = deadline_ms.saturating_sub(plan.effective.budget_seconds * 1000);

    for (index, attempt) in attempts.iter().enumerate() {
        if attempt.id.len() != 32
            || !attempt.id.bytes().all(|b| b.is_ascii_hexdigit())
            || attempt.owner.trim().is_empty()
            || !attempt
                .observation
                .valid(task, attempt.completion.is_some())
            || attempt.started_ms < earliest
            || attempt.started_ms >= deadline_ms
            || (index > 0
                && (attempts[0].id == attempt.id
                    || attempts[0].disposition() != Some(&Disposition::Retryable)))
        {
            return Err(invalid());
        }

        earliest = attempt.started_ms;
        let Some(done) = &attempt.completion else {
            continue;
        };

        if done.stdout.bytes().len() > LIMIT || done.stderr.bytes().len() > LIMIT {
            return Err(invalid());
        }

        if let Some(settings) = task.runtime.live() {
            if !done.stderr.bytes().is_empty()
                || done.stdout.bytes().len() > EVENT_LIMIT
                || done.disposition == Disposition::Retryable
                || (done.disposition == Disposition::Accepted
                    && attempt
                        .observation
                        .observed_model
                        .as_ref()
                        .is_some_and(|m| m != settings.model))
            {
                return Err(invalid());
            }

            if matches!(
                done.disposition,
                Disposition::Quota | Disposition::Unauthenticated | Disposition::Refused
            ) && done.stdout.bytes().is_empty()
            {
                continue;
            }
        }

        let response = event(
            &done.status,
            done.stdout.bytes(),
            &plan.plan_id,
            &attempt.id,
        );
        match (&done.disposition, response) {
            (
                Disposition::Accepted,
                Ok(Response::Completed {
                    claim,
                    candidate_sha256,
                }),
            ) if done.elapsed_ms <= deadline_ms - attempt.started_ms
                && hashes.get("candidate") == Some(&candidate_sha256)
                && hashes.get("submission.json")
                    == Some(&digest(
                        &submission(claim.clone(), &task.output).map_err(|_| invalid())?,
                    )) => {}
            (Disposition::Retryable, Ok(Response::Retryable {}))
            | (Disposition::Quota, Ok(Response::Quota {}))
            | (Disposition::Unauthenticated, Ok(Response::Unauthenticated {}))
            | (Disposition::Refused, Ok(Response::Refused {}))
            | (Disposition::Failed(_), _) => {}
            _ => return Err(invalid()),
        }
    }

    if accepted(attempts) != hashes.contains_key("candidate") {
        return Err(invalid());
    }

    Ok(())
}

fn start(
    local: &Local<'_>,
    store: &Store,
    dispatch: &Dispatch,
    command: Option<std::process::Command>,
) -> Result<super::process::Running, Status> {
    let Material::Awaiting(checks) = &store.material else {
        return Err(Status::Io("candidate already accepted".into()));
    };
    let scratch = super::private_dir(&store.dir)?;
    let dir = scratch.path();
    fs::write(dir.join("baseline.go"), &checks.baseline)?;
    let assignment = serde_json::to_vec(dispatch).map_err(std::io::Error::other)?;
    fs::write(dir.join("assignment.json"), assignment)?;
    if let Some(mut cmd) = command {
        let input = live::prompt(local.home(), &dispatch.assignment, &checks.baseline)?;
        local.launch_private(&mut cmd, scratch, input)
    } else {
        local.launch(&mut scripted::command(dir)?, scratch)
    }
}

pub(super) fn generate(
    store: &Mutex<Store>,
    owner: &str,
    retry: Option<&str>,
    cancel: &AtomicBool,
    launch: Option<&Launch>,
    path: &std::ffi::OsStr,
) -> Result<(), Error> {
    let mut guard = recovery::lock(store)?;

    // A control can arrive between admission by the service and thread start.
    match recovery::advance(&mut guard, false)? {
        recovery::Next::Paused => return Ok(()),
        recovery::Next::Generate => {}
        _ => {
            return Err(Error::Invalid(
                "worker assignment is no longer pending".into(),
            ));
        }
    }

    let deadline = Instant::now() + guard.remaining()?;
    authorize(guard.journal.plan.as_ref(), launch)?;
    let mut local = Local::in_dir(cancel, deadline, &guard.dir, std::ffi::OsStr::new(""))?;
    let attempt_id = guard.begin_worker(owner, retry)?;
    // Start timing only once the intent records its wall-clock start, so the
    // charged time never begins before the attempt it belongs to.
    let started = Instant::now();
    let invalid = || Error::Invalid("missing frozen worker input".into());
    let dispatch = Dispatch {
        assignment_id: guard.journal.plan_id().ok_or_else(invalid)?,
        attempt_id,
        assignment: guard.journal.assignment().cloned().ok_or_else(invalid)?,
        baseline_sha256: guard
            .journal
            .input_sha256
            .get("baseline")
            .cloned()
            .ok_or_else(invalid)?,
    };
    #[cfg(test)]
    super::tests::checkpoint("worker-intent");
    let invocation = launch
        .map(|l| l.prepare(&guard.dir, local.home(), path, Task::Candidate))
        .transpose()
        .map_err(Status::from);
    let mut reason = "worker could not start";

    let command = match invocation {
        Err(status) => Err(status),
        Ok(None) => Ok(None),
        Ok(Some(Invocation::Direct(command))) => Ok(Some(command)),
        Ok(Some(Invocation::Checked(checked))) => {
            // One durable intent covers both processes. Never hold the
            // dispatch lock while waiting for status: cancel must be able
            // to stop it.
            let refusal = checked.refusal();
            let checking = checked.start(&local);
            drop(guard);

            let released = match checking {
                Ok(withheld) => withheld.settle(&mut local)?,
                Err(status) => Err(status),
            };

            #[cfg(test)]
            super::tests::checkpoint("worker-preflight");
            guard = recovery::lock(store)?;
            guard.verify_owner()?;

            match released {
                Err(status) => {
                    reason = refusal;
                    Err(status)
                }
                // The status process exited successfully, but a pause cannot
                // leave a reusable authorization behind. complete_worker also
                // handles a concurrent cancellation or an expired deadline.
                Ok(_) if guard.journal.managed != Some(super::store::Managed::Open) => {
                    reason = "worker paused before generation. No prompt sent";
                    Err(Status::Exit(0))
                }
                Ok(_) if guard.remaining()?.is_zero() => Err(Status::Timeout),
                Ok(command) => Ok(Some(command)),
            }
        }
    };

    let child = command.and_then(|command| start(&local, &guard, &dispatch, command));
    drop(guard);
    let mut observation = Observation::default();
    let (capture, answer, workspace) = match child {
        Err(status) => (Capture::stopped(status), Err(failure(reason)), None),
        Ok(running) => {
            // An error here leaves the durable intent outstanding. No other
            // owner has a live Child with which to confirm group cleanup.
            let (mut capture, scratch) = local.collect(running)?;

            #[cfg(test)]
            if launch.is_none() {
                capture = scripted::without_test_banner(capture);
            }

            let result = if let Some(launch) = launch {
                live::normalize(
                    launch,
                    &dispatch,
                    scratch.path(),
                    &mut capture,
                    &mut observation,
                )
            } else {
                Ok(())
            }
            .and_then(|()| dispatch.validate(scratch.path(), &capture));
            (capture, result, Some(scratch))
        }
    };
    #[cfg(test)]
    super::tests::checkpoint("worker-handoff");
    let record = |answer: Result<Answer, Disposition>| -> Result<bool, Error> {
        let mut guard = recovery::lock(store)?;
        guard.complete_worker(
            owner,
            &dispatch.attempt_id,
            started.elapsed(),
            &capture,
            &observation,
            answer,
        )?;
        Ok(accepted(&guard.journal.worker_attempts))
    };
    let admitted = match record(answer) {
        Ok(admitted) => admitted,
        Err(error) => {
            // The process group is confirmed gone and only the record is
            // missing. Keep the handoff for inspection, then settle the
            // attempt as failed so the run releases its slot. If that cannot
            // be recorded either, the attempt stays outstanding and status
            // asks the operator to preserve this workspace.
            if let Some(scratch) = workspace {
                preserve(scratch, &capture);
            }

            #[cfg(test)]
            super::tests::checkpoint("worker-record");
            let reason = format!(
                "worker result could not be recorded ({error}). Workspace kept in the run directory"
            );
            record(Err(Disposition::Failed(reason))).map_err(|_| error)?
        }
    };

    if !admitted {
        return Err(Error::Unresolved(
            "worker did not supply an accepted candidate".into(),
        ));
    }

    #[cfg(test)]
    super::tests::checkpoint("worker-accepted");
    Ok(())
}

// Best effort: the journal error is what the owner reports. The streams sit
// beside the handoff as `Local::collect` keeps partial ones beside its scratch.
fn preserve(scratch: tempfile::TempDir, capture: &Capture) {
    let dir = scratch.keep();
    let _ = fs::write(dir.join("worker.stdout"), &capture.stdout);
    let _ = fs::write(dir.join("worker.stderr"), &capture.stderr);
}

#[cfg(test)]
#[test]
fn review_refuses_text_that_can_display_differently_from_the_source() {
    let ordered = include_str!("../../examples/dedup/ordered.go");
    assert!(reviewable(ordered));
    assert!(reviewable(
        "package main\n\n// Ünïcode prose stays readable.\n"
    ));
    for hidden in [
        "\0",
        "\u{7}",
        "\u{8}",
        "\r",
        "\u{b}",
        "\u{c}",
        "\u{1b}[8m",
        "\u{7f}",
        "\u{85}",
        "\u{9b}",
        "\u{ad}",
        "\u{61c}",
        "\u{180e}",
        "\u{200b}",
        "\u{200f}",
        "\u{2028}",
        "\u{202e}",
        "\u{2060}",
        "\u{2066}",
        "\u{2069}",
        "\u{feff}",
    ] {
        assert!(
            !reviewable(&format!("{ordered}// {hidden}\n")),
            "{hidden:?} accepted"
        );
    }
}
