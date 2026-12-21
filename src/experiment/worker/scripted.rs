//! The only runtime in ST.1f. The owner sends a question and a baseline.
//! The child selects its own built-in fixture and emits one terminal event.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use super::{Dispatch, Error, Event, LIMIT, Response, Runtime, bundle, digest};

pub(super) fn command(dir: &Path) -> io::Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("TMPDIR", dir);
    #[cfg(not(test))]
    cmd.arg("scripted-worker");
    #[cfg(test)]
    fixtures::configure(&mut cmd);
    Ok(cmd)
}

pub(crate) fn scripted_worker(out: &mut impl Write) -> Result<(), Error> {
    let dispatch: Dispatch =
        serde_json::from_slice(&bundle::read(Path::new("assignment.json"), LIMIT)?)?;
    let task = &dispatch.assignment;

    if !task.valid()
        || digest(&bundle::read(Path::new("baseline.go"), LIMIT)?) != dispatch.baseline_sha256
    {
        return Err(Error::Invalid("invalid scripted assignment".into()));
    }

    let code: &[u8] = match &task.runtime {
        Runtime::ScriptedOrdered {} => include_bytes!("../../../examples/dedup/ordered.go"),
        Runtime::ScriptedSorted {} => include_bytes!("../../../examples/dedup/sorted.go"),
        _ => return Err(Error::Invalid("expected a scripted assignment".into())),
    };
    let event = Event {
        assignment_id: dispatch.assignment_id,
        attempt_id: dispatch.attempt_id,
        result: Response::Completed {
            claim: "This set implementation preserves first-occurrence order.".into(),
            candidate_sha256: digest(code),
        },
    };
    #[cfg(test)]
    let event = fixtures::before_write(event)?;

    if matches!(event.result, Response::Completed { .. }) {
        File::create_new(&task.output)?.write_all(code)?;
    }

    #[cfg(test)]
    let event = fixtures::after_write(event, &task.output, out)?;
    serde_json::to_writer(out, &event)?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/scripted.rs"]
mod fixtures;

// Re-entering libtest prints a banner before the test entry point runs.
#[cfg(test)]
pub(super) fn without_test_banner(mut capture: super::Capture) -> super::Capture {
    let prefix = b"\nrunning 1 test\n";

    if capture.stdout.starts_with(prefix) {
        capture.stdout.drain(..prefix.len());
    }

    capture
}
