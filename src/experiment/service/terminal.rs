//! Canonical input throughout. A killed observer cannot strand a terminal
//! in raw mode. Only a foreground wait translates interruption to cancellation.

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::{DEFAULT_LIST_LIMIT, Error, Reply, Request, Source, client, invalid, run_id, view};

pub(in crate::experiment) fn foreground(
    submission: Source,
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
    submission: Source,
    destination: PathBuf,
    detach: bool,
    json: bool,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let request = Request::submission(submission, destination).map_err(|e| {
        if matches!(
            e,
            Error::PlanApproval | Error::UnexpectedPlanApproval | Error::ResearchApproval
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
        && let Some(snapshot) = watch(run_id, out, cancel)?
        && snapshot.unresolved()
    {
        return Err(Error::Unresolved(format!(
            "{run_id}. Inspect with tho status {run_id}"
        )));
    }

    Ok(())
}

fn display(out: &mut impl Write, text: &str) -> Result<bool, Error> {
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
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

fn input(cancel: &AtomicBool) -> io::Result<Option<String>> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let input = io::stdin();

    for _ in 0..10 {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Some("q".into()));
        }

        if input.is_terminal() {
            let mut fds = [PollFd::new(&input, PollFlags::IN)];
            match poll(&mut fds, Some(&Timespec::default())) {
                Ok(0) | Err(rustix::io::Errno::INTR) => {}
                Ok(_) => {
                    let mut buf = [0; 128];
                    let n = rustix::io::read(&input, &mut buf[..])?;

                    if n == 0 {
                        return Ok(Some("q".into()));
                    }

                    return Ok(Some(String::from_utf8_lossy(&buf[..n]).trim().to_owned()));
                }
                Err(e) => return Err(e.into()),
            }
        }

        thread::sleep(Duration::from_millis(50));
    }

    Ok(None)
}

pub(crate) fn browse(out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
    let request = Request::List {
        limit: DEFAULT_LIST_LIMIT,
        before: None,
        watch: true,
    };
    let mut previous = String::new();
    loop {
        let text = view::menu(client::inspect(&request)?)?;

        if text != previous {
            if !display(
                out,
                &format!("{text}\nEnter a run ID to attach or q then Enter to quit."),
            )? {
                return Ok(());
            }

            previous = text;
        }

        if let Some(line) = input(cancel)? {
            if line == "q" {
                return Ok(());
            }

            if let Some(id) = run_id(line.as_ref()) {
                return attach(id, out, cancel);
            }

            previous.clear();
        }
    }
}

pub(crate) fn attach(id: String, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
    watch(&id, out, cancel).map(|_| ())
}

// Only the submitting command interprets the verdict. A detached observer
// has no final snapshot and must not infer one from an earlier frame.
fn watch(
    id: &str,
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

        if input(cancel)?.as_deref() == Some("q") {
            break;
        }
    }

    display(
        out,
        &format!("Detached from {id}. Reattach with tho attach {id}"),
    )?;
    Ok(None)
}
