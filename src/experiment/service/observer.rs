//! A foreground wait owns cancellation. Observers can disconnect at
//! any point without changing the submission, reservation or verdict.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::{Error, Reply, Request, Source as Submission, client, invalid, view};

const REFRESH: Duration = Duration::from_millis(500);

pub(in crate::experiment) fn foreground(
    submission: Submission,
    out: &std::path::Path,
    inputs: String,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("cancelled before submission"));
    }

    let request = Request::resolved(submission, out, inputs)?;
    let Reply::Accepted { run_id, .. } = client::managed(&request)? else {
        return Err(invalid("acceptance unconfirmed. Check tho list"));
    };
    let status = Request::Status(run_id.clone());
    let mut cancelled = false;
    loop {
        if !cancelled && cancel.load(Ordering::Relaxed) {
            client::managed(&Request::control(run_id.clone(), super::Control::Cancel))?;
            cancelled = true;
        }

        #[cfg(test)]
        super::super::tests::checkpoint("foreground-poll");
        let Reply::Status(view) = client::inspect(&status)? else {
            return Err(invalid(format!("inspect tho status {run_id}")));
        };

        if !view.watching() {
            if view.unresolved() || !view.complete() {
                return Err(Error::Unresolved(view.render()));
            }

            return Ok(view.render());
        }

        thread::sleep(Duration::from_millis(100));
    }
}

pub(crate) fn detach(
    submission: Submission,
    destination: PathBuf,
    json: bool,
    out: &mut impl Write,
) -> Result<(), Error> {
    let request = Request::submission(submission, destination).map_err(|e| {
        if matches!(
            e,
            Error::PlanApproval
                | Error::UnexpectedPlanApproval
                | Error::ResearchApproval
                | Error::ResearchGrantRequired(_)
        ) {
            return e;
        }

        invalid(format!(
            "submission not sent ({e}). Check the input and output paths"
        ))
    })?;
    let reply = client::managed(&request)?;
    let Reply::Accepted { ref run_id, .. } = reply else {
        return Err(invalid("acceptance unconfirmed. Check tho list"));
    };

    let id = run_id.clone();
    let receipt = view::render(reply, json, false)?;
    writeln!(out, "{receipt}")
        .and_then(|()| out.flush())
        .map_err(|e| {
            invalid(format!(
                "{id} accepted, receipt output failed ({e}). Check tho status {id}"
            ))
        })
}

/// Only for passive output after the owner request has returned.
/// Return false when the observer disconnects.
pub(crate) fn write_observation(
    out: &mut impl Write,
    text: &str,
    cancel: &AtomicBool,
    observing: &AtomicBool,
) -> Result<bool, Error> {
    let text = format!("{text}\n");
    // Arm shutdown after the RPC. A signal before this store sets cancel,
    // and a later signal can interrupt a blocked write. Even one final
    // byte could otherwise wait forever for a reader that has left.
    observing.store(true, Ordering::SeqCst);

    if cancel.load(Ordering::SeqCst) {
        observing.store(false, Ordering::SeqCst);
        return Ok(false);
    }

    let result = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    observing.store(false, Ordering::SeqCst);

    match result {
        Ok(()) => Ok(true),
        Err(e)
            if e.kind() == io::ErrorKind::BrokenPipe
                || (e.kind() == io::ErrorKind::WouldBlock && cancel.load(Ordering::Relaxed))
                || e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) =>
        {
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

/// The first contact may reconcile an interrupted run or finish publication.
/// Later reads must not replace a lost owner with a new one.
pub(crate) fn attach(
    id: String,
    out: &mut impl Write,
    cancel: &AtomicBool,
    observing: &AtomicBool,
) -> Result<(), Error> {
    let request = Request::Attach(id.clone());
    let mut first = true;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }

        let result = if first {
            client::managed(&request)
        } else {
            client::inspect(&request)
        };

        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }

        let reply = result
            .map_err(|e| invalid(format!("{id}: view is stale ({e}). Check tho status {id}")))?;
        let Reply::Status(snapshot) = reply else {
            return Err(invalid("unexpected attachment reply"));
        };

        if !first && snapshot.recorded() && !snapshot.complete() {
            return Err(invalid(format!(
                "{id}: disconnected, view is stale. Check tho status {id} or tho attach {id}"
            )));
        }

        first = false;
        let mut text = snapshot.render();

        if snapshot.watching() {
            text.push_str(&format!(
                "\nDetach with Ctrl-C. Reattach with tho attach {id}. To cancel, use tho cancel {id}."
            ));
        }

        if !write_observation(out, &text, cancel, observing)? || !snapshot.watching() {
            return Ok(());
        }

        thread::sleep(REFRESH);
    }
}

#[test]
fn an_interrupted_observer_does_not_start_another_write() {
    let cancel = AtomicBool::new(true);
    let observing = AtomicBool::new(false);
    let mut out = Vec::new();
    attach(
        String::from("run-interrupted"),
        &mut out,
        &cancel,
        &observing,
    )
    .unwrap();
    assert!(out.is_empty());
    assert!(!write_observation(&mut out, "next frame", &cancel, &observing).unwrap());
    assert!(out.is_empty());
    assert!(!observing.load(Ordering::SeqCst));
}
