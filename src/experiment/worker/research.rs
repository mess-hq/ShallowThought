//! One read-only Codex turn between correctness probes. The provider
//! receives a fresh working directory containing only the response schema.

use std::ffi::OsStr;
use std::io::{self, Seek, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use super::{
    Capture, Error, Launch, Local, Observation, Status, Store, codex, live::ProtocolError, recovery,
};
use crate::experiment::{
    investigation::research::{Disposition, FailureKind, Request},
    private_dir,
    process::Running,
};

pub(in crate::experiment) fn research(
    store: &Mutex<Store>,
    mut guard: MutexGuard<'_, Store>,
    owner: &str,
    launch: &Launch,
    path: &OsStr,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), Error> {
    let model = guard
        .journal
        .plan
        .as_ref()
        .and_then(|p| p.effective.research())
        .and_then(|r| r.runtime.live())
        .ok_or_else(|| Error::Invalid("missing research runtime".into()))?
        .model
        .to_owned();
    let attempt = guard.begin_research(owner, launch)?;
    let started = Instant::now();
    #[cfg(test)]
    crate::experiment::tests::checkpoint("research-intent");

    // The mutex covers admission and spawn, never the wait for a reply.
    // A failed collection leaves the intent outstanding, including on restart.
    let child = if guard.remaining()?.is_zero() {
        Err(Status::Timeout)
    } else {
        start(launch, &attempt.request, path, cancel, deadline)
    };

    drop(guard);

    let capture = match child {
        Ok((mut local, running)) => local.finish(running)?,
        Err(status) => Capture::stopped(status),
    };

    let mut observation = Observation::default();
    let disposition = decode(&capture, &attempt.request, &model, &mut observation);

    let status = match capture.status {
        Status::Io(_) => Status::Io("worker I/O failed".into()),
        status => status,
    };

    #[cfg(test)]
    crate::experiment::tests::checkpoint("research-handoff");
    recovery::lock(store)?.complete_research(
        &attempt,
        started.elapsed(),
        status,
        observation,
        disposition,
    )?;
    #[cfg(test)]
    crate::experiment::tests::checkpoint("research-committed");
    Ok(())
}

fn start<'a>(
    launch: &Launch,
    request: &Request,
    path: &OsStr,
    cancel: &'a AtomicBool,
    deadline: Instant,
) -> Result<(Local<'a>, Running), Status> {
    let local = Local::new(cancel, deadline)?;
    let scratch = private_dir(local.home())?;
    let mut command = launch.research(scratch.path(), path)?;
    let mut input = tempfile::tempfile_in(local.home())?;
    let bytes = serde_json::to_vec(request).map_err(io::Error::other)?;
    input.write_all(&bytes)?;
    input.rewind()?;
    let running = local.launch_private(&mut command, scratch, input)?;
    Ok((local, running))
}

fn decode(
    capture: &Capture,
    request: &Request,
    model: &str,
    observation: &mut Observation,
) -> Disposition {
    let success = capture.status == Status::Exit(0);
    let answer = codex::research_message(&capture.stdout, &capture.stderr, success, observation);

    // Decode available usage even when a nonzero exit, truncated stream
    // or late cancellation overrides a seemingly valid final message.
    let cause = match answer {
        Err(ProtocolError::Quota) => FailureKind::Quota,
        Err(ProtocolError::Unauthenticated) => FailureKind::Unauthenticated,
        Err(ProtocolError::Refused) => FailureKind::Refused,
        _ if !success => FailureKind::Process,
        Err(ProtocolError::Invalid(_)) => FailureKind::Protocol,
        Ok(_)
            if observation
                .observed_model
                .as_deref()
                .is_some_and(|m| m != model) =>
        {
            FailureKind::Model
        }
        Ok(message) => return Disposition::check(message, request),
    };

    Disposition::Failed(cause)
}
