//! One owned process from launch to confirmed cleanup. The leader is reaped
//! only after its group was signalled, so its ID cannot pass to another
//! process first. Whatever cannot be confirmed is reported as uncertain.

use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::Child;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use thiserror::Error;

use super::backend::{Backend, Event, Usage};
use super::scratch::{Scratch, Used};
use super::streams::Streams;
use super::{Control, describe};
use crate::experiment::execution::{Status, number};

/// How often a running program is measured. Part of the policy.
pub(super) const TICK: Duration = Duration::from_millis(5);
/// How long each stage of stopping may take. Giving up blocks the runner for
/// good, so this is patient. A confirmed stop returns at once.
pub(super) const GRACE: Duration = Duration::from_secs(5);

const KILLED: u32 = libc::SIGKILL.unsigned_abs();
const FILE_TOO_LARGE: u32 = libc::SIGXFSZ.unsigned_abs();

/// Why one launch stopped. The checker compares the words of an exit and a
/// signal with the record, in evidence saved earlier too.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(super) enum End {
    #[error("exit {0}")]
    Exit(u32),
    #[error("signal {0}")]
    Signal(u32),
    #[error("wall limit reached")]
    Timeout,
    #[error("CPU limit exceeded")]
    Cpu,
    #[error("memory limit exceeded")]
    Memory,
    #[error("scratch limit exceeded")]
    Scratch,
    #[error("output limit exceeded")]
    Output,
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Io(String),
    #[error("the launcher stopped before the program: {0}")]
    Unlaunched(String),
    #[error("uncertain: {0}")]
    Uncertain(String),
}

impl End {
    /// An ending the record cannot state is the host's failure to read one.
    pub fn read(code: Option<i32>, signal: Option<i32>) -> Self {
        let ended = match (code, signal) {
            (Some(code), _) => number(Status::Exit, code).map(Self::Exit),
            (None, Some(signal)) => number(Status::Signal, signal).map(Self::Signal),
            (None, None) => None,
        };

        ended.unwrap_or_else(|| {
            Self::Io(format!(
                "unreadable exit status: code {code:?}, signal {signal:?}"
            ))
        })
    }
}

/// What remains of the phase budget for this launch.
#[derive(Clone, Copy, Debug)]
pub(super) struct Budget<'a> {
    pub deadline: Instant,
    pub cpu: Duration,
    pub memory_bytes: u64,
    /// Not only what remains. Earlier files count towards its limit.
    pub scratch: &'a Scratch,
}

impl Budget<'_> {
    // The memory of the launcher is not the program's and is gone with it.
    fn exceeded(&self, usage: Option<Usage>, running: bool) -> Option<End> {
        let usage = usage?;

        if usage.cpu > self.cpu {
            Some(End::Cpu)
        } else if running && usage.peak_bytes > self.memory_bytes {
            Some(End::Memory)
        } else {
            None
        }
    }

    // Nobody can vouch for a file that cannot be measured.
    fn overfilled(&self, used: &io::Result<Used>) -> Option<End> {
        match used {
            Ok(used) => self.scratch.exceeded(used).then_some(End::Scratch),
            Err(e) => Some(End::Io(format!("cannot measure scratch: {}", describe(e)))),
        }
    }
}

pub(super) struct Settled {
    pub end: End,
    pub group: Pid,
    pub reached: Option<bool>,
    pub usage: Option<Usage>,
    /// What the whole phase left once this launch was over. `None` if that could
    /// not be measured, which is never a clean ending.
    pub scratch: Option<Used>,
    /// When the program was seen to have ended or had to be stopped. Cleanup
    /// comes after.
    pub ended: Instant,
    pub cleanup: Duration,
}

struct Watched {
    /// `None` when the leader exited and nothing else was exceeded or lost. What
    /// it left in scratch is still to be measured.
    stop: Option<End>,
    usage: Option<Usage>,
    ended: Instant,
}

struct Released {
    code: Option<i32>,
    signal: Option<i32>,
    reached: Option<bool>,
    usage: Option<Usage>,
}

pub(super) fn settle<B: Backend>(
    backend: &B,
    mut child: Child,
    budget: &Budget<'_>,
    control: &Control<'_>,
    streams: &mut Streams,
) -> Settled {
    let pid = Pid::from_child(&child);
    let before = streams.mark();
    backend.observe(Event::Started(pid));

    let mut watched = match streams.attach(&mut child) {
        Ok(()) => watch(backend, pid, budget, control, streams),
        Err(e) => Ok(Watched {
            stop: Some(End::Io(describe(&e))),
            usage: None,
            ended: Instant::now(),
        }),
    };

    let stopping = Instant::now();

    let released = match &watched {
        Ok(_) => release(backend, &mut child, pid, streams),
        // Another reaper took the leader. Its ID may already name a process
        // that is not ours, so signal nothing.
        Err(e) => Err(io::Error::other(format!("lost the child process: {e}"))),
    };

    let cleanup = stopping.elapsed();
    // Only now can a stopped group write no more. A finished program is held to
    // this size, and the same size goes on record.
    let scratch = budget.scratch.used();

    let (end, reached, last) = match released {
        Ok(released) => {
            let stop = watched
                .as_mut()
                .ok()
                .and_then(|watched| watched.stop.take());

            let end = if released.reached == Some(false) {
                unlaunched(stop, &released, streams.rewind(before))
            } else {
                decide(stop, &released, budget, &scratch, streams)
            };

            (end, released.reached, released.usage)
        }
        Err(e) => {
            // Keep what already arrived. Nobody can say the rest is complete.
            let _ = streams.pump();
            streams.abandon();
            (End::Uncertain(describe(&e)), None, None)
        }
    };

    Settled {
        end,
        group: pid,
        reached,
        usage: last.or(watched.as_ref().ok().and_then(|watched| watched.usage)),
        scratch: scratch.ok(),
        ended: watched.map_or(stopping, |watched| watched.ended),
        cleanup,
    }
}

// An error means the child is no longer ours to wait for.
fn watch<B: Backend>(
    backend: &B,
    pid: Pid,
    budget: &Budget<'_>,
    control: &Control<'_>,
    streams: &mut Streams,
) -> Result<Watched, Errno> {
    let mut running = false;
    let mut seen = 0;

    loop {
        let done = exited(pid)?;
        let pumped = streams.pump();

        if !running && matches!(backend.reached(pid), Ok(true)) {
            running = true;
            backend.observe(Event::Running(pid));
        }

        if streams.stdout.bytes.len() > seen {
            seen = streams.stdout.bytes.len();
            backend.observe(Event::Output(&streams.stdout.bytes));
        }

        let usage = backend.usage(pid);
        let ended = Instant::now();
        let known = usage.as_ref().ok().copied().flatten();

        // A finished program is reported as finished even if a cancellation
        // arrived meanwhile. Exceeding a limit always counts against it.
        let stop = if let Err(e) = pumped {
            Some(End::Io(describe(&e)))
        } else if streams.truncated() {
            Some(End::Output)
        } else if ended >= budget.deadline {
            Some(End::Timeout)
        } else if let Err(e) = usage {
            Some(End::Io(format!(
                "cannot measure the program: {}",
                describe(&e)
            )))
        } else if let Some(end) = budget.exceeded(known, running) {
            Some(end)
        } else if done {
            None
        } else if let Some(end) = budget.overfilled(&budget.scratch.used()) {
            Some(end)
        } else if control.cancel.load(Ordering::Relaxed) {
            Some(End::Cancelled)
        } else {
            None
        };

        if done || stop.is_some() {
            return Ok(Watched {
                stop,
                usage: known,
                ended,
            });
        }

        thread::sleep(TICK);
    }
}

// macOS also answers for a stopped child, although only exits were asked for.
// A program that stops itself is still running and still owes an ending.
fn exited(pid: Pid) -> Result<bool, Errno> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;

    loop {
        match waitid(WaitId::Pid(pid), options) {
            Err(Errno::INTR) => {}
            Err(e) => return Err(e),
            Ok(status) => {
                return Ok(status.is_some_and(|s| s.exited() || s.killed() || s.dumped()));
            }
        }
    }
}

// Stop the whole group, then prove it. The unreaped leader keeps both its ID
// and its final accounting until everything has been read from it.
fn release<B: Backend>(
    backend: &B,
    child: &mut Child,
    pid: Pid,
    streams: &mut Streams,
) -> io::Result<Released> {
    let killed = kill_process_group(pid, Signal::KILL);
    let until = Instant::now() + GRACE;

    if killed.is_err() && !exited(pid)? {
        let _ = child.kill();
    }

    while !exited(pid)? {
        if Instant::now() >= until {
            return Err(io::Error::other("the process did not stop"));
        }

        thread::sleep(TICK);
    }

    let reached = backend.reached(pid).ok();
    let usage = backend.usage(pid).ok().flatten();
    let exit = child.wait()?;
    backend.confirm(killed, pid)?;
    streams.close(GRACE)?;
    Ok(Released {
        code: exit.code(),
        signal: exit.signal(),
        reached,
        usage,
    })
}

// Status, output and use would describe the launcher. None of it may pass for
// the program's own, not even as a limit that the launcher exceeded. What the
// host decided or could not do stays what it is.
fn unlaunched(stop: Option<End>, released: &Released, said: Option<Vec<u8>>) -> End {
    // Half a private path could no longer be recognized and removed.
    let said = said.map_or("its message was too long to keep".into(), |said| {
        String::from_utf8_lossy(&said).trim().to_owned()
    });

    match stop {
        Some(stop @ (End::Timeout | End::Cancelled | End::Io(_))) => stop,
        stop => End::Unlaunched(format!(
            "{}. {said}",
            stop.unwrap_or_else(|| End::read(released.code, released.signal)),
        )),
    }
}

fn decide(
    stop: Option<End>,
    released: &Released,
    budget: &Budget<'_>,
    scratch: &io::Result<Used>,
    streams: &Streams,
) -> End {
    if streams.truncated() {
        return End::Output;
    }

    if let Some(stop) = stop {
        return stop;
    }

    if released.reached.is_none() {
        return End::Uncertain("cannot tell which program exited".into());
    }

    // The whole group is gone, so its files are as long as they will ever be.
    if let Some(end) = budget.overfilled(scratch) {
        return end;
    }

    // The kernel stops a program at these limits with a signal of its own.
    let full = released
        .usage
        .is_some_and(|usage| usage.peak_bytes >= budget.memory_bytes);
    match End::read(released.code, released.signal) {
        End::Signal(KILLED) if full => End::Memory,
        End::Signal(FILE_TOO_LARGE) => End::Scratch,
        exit => exit,
    }
}
