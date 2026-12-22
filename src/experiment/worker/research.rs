//! One read-only Codex turn between correctness probes. The provider
//! receives a fresh working directory containing only the response schema.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use tempfile::TempDir;

use super::{
    Capture, Error, Launch, Local, Observation, Status, Store, codex, live::ProtocolError, recovery,
};
use crate::experiment::{
    investigation::research::{Disposition, FailureKind, Request},
    private_dir,
    process::Running,
};

// Everything a turn needs before its request exists. A failure to prepare
// it cannot have reached the provider and must not spend the turn.
struct Workspace<'a> {
    local: Local<'a>,
    scratch: TempDir,
    input: File,
    command: Command,
}

impl<'a> Workspace<'a> {
    fn prepare(
        launch: &Launch,
        path: &OsStr,
        cancel: &'a AtomicBool,
        deadline: Instant,
        schema: &str,
    ) -> io::Result<Self> {
        let local = Local::new(cancel, deadline)?;
        let scratch = private_dir(local.home())?;
        let input = tempfile::tempfile_in(local.home())?;
        let command = launch.research(scratch.path(), path, schema)?;
        Ok(Self {
            local,
            scratch,
            input,
            command,
        })
    }

    fn start(mut self, request: &Request) -> Result<(Local<'a>, Running), Status> {
        let bytes = serde_json::to_vec(request).map_err(io::Error::other)?;
        self.input.write_all(&bytes)?;
        self.input.rewind()?;
        let running = self
            .local
            .launch_private(&mut self.command, self.scratch, self.input)?;
        Ok((self.local, running))
    }
}

pub(in crate::experiment) fn research(
    store: &Mutex<Store>,
    mut guard: MutexGuard<'_, Store>,
    owner: &str,
    launch: &Launch,
    path: &OsStr,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), Error> {
    let policy = guard
        .journal
        .plan
        .as_ref()
        .and_then(|p| p.effective.research())
        .ok_or_else(|| Error::Invalid("missing research policy".into()))?;
    let model = policy
        .runtime
        .live()
        .ok_or_else(|| Error::Invalid("missing research runtime".into()))?
        .model
        .to_owned();
    let workspace = Workspace::prepare(launch, path, cancel, deadline, policy.terms().schema)
        .map_err(|e| Error::Invalid(format!("research workspace unavailable: {e}")))?;
    let attempt = guard.begin_research(owner, launch)?;
    let started = Instant::now();
    #[cfg(test)]
    {
        crate::experiment::tests::checkpoint("research-intent");
        crate::experiment::tests::checkpoint(&format!(
            "research-intent-{}",
            guard.journal.research_attempts().len()
        ));
    }

    // The mutex covers admission and spawn, never the wait for a reply.
    // A failed collection leaves the intent outstanding, including on restart.
    let child = if guard.remaining()?.is_zero() {
        Err(Status::Timeout)
    } else {
        workspace.start(&attempt.request)
    };

    drop(guard);

    let mut observation = Observation::default();

    let (status, disposition) = match child {
        Ok((mut local, running)) => {
            let capture = local.finish(running)?;
            let disposition = decode(&capture, &attempt.request, &model, &mut observation);
            (capture.status, disposition)
        }
        Err(status) => (status, Disposition::Failed(FailureKind::Launch)),
    };

    let status = match status {
        Status::Io(_) => Status::Io("worker I/O failed".into()),
        status => status,
    };

    #[cfg(test)]
    {
        crate::experiment::tests::checkpoint("research-handoff");
        let count = recovery::lock(store)?.journal.research_attempts().len();
        crate::experiment::tests::checkpoint(&format!("research-handoff-{count}"));
    }
    recovery::lock(store)?.complete_research(
        &attempt,
        started.elapsed(),
        status,
        observation,
        disposition,
    )?;
    #[cfg(test)]
    {
        crate::experiment::tests::checkpoint("research-committed");
        let count = recovery::lock(store)?.journal.research_attempts().len();
        crate::experiment::tests::checkpoint(&format!("research-committed-{count}"));
    }
    Ok(())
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
