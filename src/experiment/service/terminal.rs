//! Canonical input throughout. A killed observer cannot strand a terminal
//! in raw mode. Only a foreground wait translates interruption to cancellation.

pub(in crate::experiment) mod input;

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::{
    Error, MENU_LIST_LIMIT, MENU_TIMEOUT, Reply, Request, Source as Submission, client, invalid,
    view,
};
use input::{Event, Input, Source};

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

pub(crate) fn run(
    submission: Submission,
    destination: PathBuf,
    detach: bool,
    json: bool,
    out: &mut impl Write,
    cancel: &AtomicBool,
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

    if detach {
        let id = run_id.clone();
        writeln!(out, "{}", view::render(reply, json, false)?).map_err(|e| {
            invalid(format!(
                "{id} accepted, receipt output failed ({e}). Check tho status {id}"
            ))
        })?;
        return Ok(());
    }

    if display(out, &format!("Accepted {run_id}"))?
        && let Some(snapshot) = watch(run_id, &mut Input::stdin(), out, cancel)?
        && snapshot.unresolved()
    {
        return Err(Error::Unresolved(format!(
            "{run_id}. Inspect with tho status {run_id}"
        )));
    }

    Ok(())
}

fn display(out: &mut impl Write, text: &str) -> Result<bool, Error> {
    emit(out, &format!("{text}\n"))
}

/// Writes text as one piece. Returns false once nobody can read it.
pub(in crate::experiment) fn emit(out: &mut impl Write, text: &str) -> Result<bool, Error> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => Ok(true),
        Err(e)
            if e.kind() == io::ErrorKind::BrokenPipe
                || e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) =>
        {
            Ok(false)
        }
        Err(e) => Err(e.into()),
    }
}

/// The menu of recent runs, or `None` before the first one. Asking counts as
/// watching, so a live owner stays available while the menu is open.
pub(in crate::experiment) fn recent() -> Result<Option<String>, Error> {
    let request = Request::List {
        limit: MENU_LIST_LIMIT,
        before: None,
        watch: true,
    };
    view::menu(client::inspect_within(&request, MENU_TIMEOUT)?)
}

/// Finds a run without starting anything or changing who owns it.
pub(in crate::experiment) fn check(id: &str) -> Result<(), Error> {
    client::inspect(&Request::Status(id.to_owned())).map(|_| ())
}

pub(crate) fn attach(id: String, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
    observe(&id, &mut Input::stdin(), out, cancel)
}

/// Attaches using the caller's input, which may already hold typed text.
pub(in crate::experiment) fn observe(
    id: &str,
    input: &mut Input<impl Source>,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    watch(id, input, out, cancel).map(|_| ())
}

// Only the submitting command interprets the verdict. A detached observer
// has no final snapshot and must not infer one from an earlier frame.
fn watch(
    id: &str,
    input: &mut Input<impl Source>,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<Option<Box<view::Snapshot>>, Error> {
    let request = Request::Attach(id.to_owned());
    let mut first = true;

    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let result = if first {
            client::managed(&request)
        } else {
            client::inspect(&request)
        };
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
                "\nDetach with q then Enter or Ctrl-C. To cancel, use tho cancel {id}."
            ));
        }

        if !display(out, &text)? {
            return Ok(None);
        }

        if !snapshot.watching() {
            return Ok(Some(snapshot));
        }

        match input.next(REFRESH, cancel)? {
            Event::Closed => break,
            Event::Line(line) if line.trim() == "q" => break,
            _ => {}
        }
    }

    display(
        out,
        &format!("Detached from {id}. Reattach with tho attach {id}"),
    )?;
    Ok(None)
}
