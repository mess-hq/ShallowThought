//! One read-only turn in a fresh workspace. Provider adapters own the
//! command, any private login check and the native response envelope.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Seek, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::{
    Capture, Error, Launch, Local, Observation, Status, Store, live::ProtocolError,
    provider::Invocation, recovery,
};
use crate::experiment::{
    investigation::{
        research::{Disposition, FailureKind},
        synthesis,
    },
    private_dir,
    process::Running,
    store::now_ms,
};

// A fresh turn needs only a launch context and a schema. Its caller
// decides when to record intent and accounts for preparation failures.
pub(in crate::experiment) struct Workspace<'a> {
    local: Local<'a>,
    scratch: TempDir,
    input: File,
    invocation: Invocation,
}

impl<'a> Workspace<'a> {
    pub fn prepare(
        launch: &Launch,
        path: &OsStr,
        cancel: &'a AtomicBool,
        deadline: Instant,
        schema: &str,
    ) -> io::Result<Self> {
        let local = Local::new(cancel, deadline)?;
        let scratch = private_dir(local.home())?;
        let input = tempfile::tempfile_in(local.home())?;
        let invocation = launch.read_only(scratch.path(), path, schema)?;
        Ok(Self {
            local,
            scratch,
            input,
            invocation,
        })
    }

    pub fn start(mut self, request: &impl serde::Serialize) -> Result<Pending<'a>, Status> {
        let bytes = serde_json::to_vec(request).map_err(io::Error::other)?;
        self.input.write_all(&bytes)?;
        self.input.rewind()?;

        if let Some(check) = &mut self.invocation.preflight {
            let child = check.start(&self.local)?;
            return Ok(Pending::Checking(Box::new(self), child));
        }

        self.send()
            .map(|(local, child)| Pending::Sent(local, child))
    }

    fn send(mut self) -> Result<(Local<'a>, Running), Status> {
        let running =
            self.local
                .launch_private(&mut self.invocation.generate, self.scratch, self.input)?;
        Ok((self.local, running))
    }
}

/// Both phases use one durable intent. Wait outside the dispatch lock so
/// cancellation and the original deadline also apply during authentication.
pub(in crate::experiment) enum Pending<'a> {
    Checking(Box<Workspace<'a>>, Running),
    Sent(Local<'a>, Running),
}

pub(in crate::experiment) struct ReadOnlyWorker<'a> {
    pub store: &'a Mutex<Store>,
    pub owner: &'a str,
    pub launch: &'a Launch,
    pub path: &'a OsStr,
    pub cancel: &'a AtomicBool,
    pub deadline: Instant,
}

impl ReadOnlyWorker<'_> {
    pub fn research(&self, mut guard: MutexGuard<'_, Store>) -> Result<(), Error> {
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
        let workspace = Workspace::prepare(
            self.launch,
            self.path,
            self.cancel,
            self.deadline,
            policy.terms().schema,
        )
        .map_err(|e| Error::Invalid(format!("research workspace unavailable: {e}")))?;
        let attempt = guard.begin_research(self.owner, self.launch)?;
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

        let reply = Reply::collect(child, &model, self.launch, || Ok(()))?;
        let disposition = reply.message.map_or_else(Disposition::Failed, |text| {
            Disposition::check(text, &attempt.request)
        });

        #[cfg(test)]
        {
            crate::experiment::tests::checkpoint("research-handoff");
            let count = recovery::lock(self.store)?
                .journal
                .research_attempts()
                .len();
            crate::experiment::tests::checkpoint(&format!("research-handoff-{count}"));
        }
        recovery::lock(self.store)?.complete_research(
            &attempt,
            started.elapsed(),
            reply.status,
            reply.observation,
            disposition,
        )?;
        #[cfg(test)]
        {
            crate::experiment::tests::checkpoint("research-committed");
            let count = recovery::lock(self.store)?
                .journal
                .research_attempts()
                .len();
            crate::experiment::tests::checkpoint(&format!("research-committed-{count}"));
        }
        Ok(())
    }

    pub fn synthesize(&self, mut guard: MutexGuard<'_, Store>) -> Result<(), Error> {
        let (attempt, request) = guard.begin_synthesis(self.owner, self.launch)?;
        let started = Instant::now();
        let remaining = Duration::from_millis(attempt.deadline_unix_ms.saturating_sub(now_ms()?));
        let end = self
            .deadline
            .min(started + remaining.min(Duration::from_millis(synthesis::MAX_MS)));
        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-intent");

        // A known failure to prepare or spawn settles this one attempt.
        // Unconfirmed child cleanup leaves the intent outstanding.
        let child = if now_ms()? >= attempt.deadline_unix_ms {
            Err(Status::Timeout)
        } else {
            Workspace::prepare(self.launch, self.path, self.cancel, end, synthesis::SCHEMA)
                .map_err(Status::from)
                .and_then(|workspace| workspace.start(&request))
        };

        drop(guard);
        let reply = Reply::collect(child, &attempt.requested_model, self.launch, || Ok(()))?;
        let disposition = reply
            .message
            .map_or_else(synthesis::Disposition::Failed, |text| {
                synthesis::Disposition::check(text, &request)
            });

        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-handoff");
        recovery::lock(self.store)?.complete_synthesis(
            &attempt,
            started.elapsed(),
            reply.status,
            reply.observation,
            disposition,
        )?;
        #[cfg(test)]
        crate::experiment::tests::checkpoint("synthesis-committed");
        Ok(())
    }
}

pub(in crate::experiment) struct Reply {
    pub status: Status,
    pub observation: Observation,
    pub preflight_confirmed: Option<bool>,
    pub message: Result<String, FailureKind>,
}

impl Reply {
    pub fn collect<G>(
        child: Result<Pending<'_>, Status>,
        model: &str,
        launch: &Launch,
        before_send: impl FnOnce() -> Result<G, Status>,
    ) -> Result<Self, Error> {
        let mut observation = Observation::default();

        let (child, preflight_confirmed) = match child {
            Ok(Pending::Checking(mut workspace, running)) => {
                let check = workspace
                    .invocation
                    .preflight
                    .take()
                    .ok_or_else(|| Error::Invalid("missing provider login check".into()))?;

                if let Some(status) = check.rejection(&mut workspace.local, running)? {
                    return Ok(Self {
                        status: sanitized(status),
                        observation,
                        preflight_confirmed: Some(false),
                        message: Err(FailureKind::Unauthenticated),
                    });
                }

                // Hold the owner's guard across spawn, never across a wait.
                (
                    before_send().and_then(|_guard| workspace.send()),
                    Some(true),
                )
            }
            Ok(Pending::Sent(local, running)) => (Ok((local, running)), None),
            Err(status) => (Err(status), None),
        };

        let (status, message) = match child {
            Ok((mut local, running)) => {
                let capture = local.finish(running)?;
                let message = decode(launch, &capture, model, &mut observation);
                (capture.status, message)
            }
            Err(status) => (status, Err(FailureKind::Launch)),
        };

        Ok(Self {
            status: sanitized(status),
            observation,
            preflight_confirmed,
            message,
        })
    }
}

fn sanitized(status: Status) -> Status {
    match status {
        Status::Io(_) => Status::Io("worker I/O failed".into()),
        status => status,
    }
}

fn decode(
    launch: &Launch,
    capture: &Capture,
    model: &str,
    observation: &mut Observation,
) -> Result<String, FailureKind> {
    let success = capture.status == Status::Exit(0);
    let answer = launch.read_only_message(
        model,
        &capture.stdout,
        &capture.stderr,
        success,
        observation,
    );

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
        Ok(message) => return Ok(message),
    };

    Err(cause)
}
