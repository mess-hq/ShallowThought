//! The watchdog owns the only nonblocking write that releases an exec.
//! It never calls the journal, progress sink, child wait or stream pump.

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver, Sender};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{SendFlags, send};
use rustix::process::{Pid, getpgid};

use super::*;
use boundary::{Boundary, counter};
use std::sync::mpsc::RecvTimeoutError;

#[cfg(test)]
mod tests;

pub(in crate::experiment) trait Surface: Sync {
    fn elapsed(&self, start: Instant) -> Result<Duration>;
    fn sample(&self, start: Instant) -> io::Result<Reading>;
    fn verify(&self, pid: i32) -> bool;
    fn terminate(&self) -> bool;
}

pub(in crate::experiment) struct Leaf<'a> {
    pub boundary: &'a Boundary,
    pub expected: &'a Applied,
    pub clock: Option<(policy::Origin, u64)>,
}

impl Surface for Leaf<'_> {
    fn elapsed(&self, start: Instant) -> Result<Duration> {
        policy::phase_elapsed(start.elapsed(), self.clock, Origin::elapsed)
    }

    fn sample(&self, start: Instant) -> io::Result<Reading> {
        let leaf = &self.boundary.leaf;
        let scratch = self.boundary.root.join("scratch");
        let mut logical = 0u64;

        for file in fs::read_dir(scratch)? {
            let meta = file?.metadata()?;

            if !meta.is_file() {
                return Err(io::Error::other("unexpected scratch entry"));
            }

            logical = logical
                .checked_add(meta.len())
                .ok_or(io::ErrorKind::InvalidData)?;
        }

        let mut usage = self.boundary.reading(start)?;
        let elapsed = self.elapsed(start).map_err(io::Error::other)?;
        usage.wall_us = u64::try_from(elapsed.as_micros()).map_err(io::Error::other)?;

        Ok(Reading {
            logical,
            throttled_us: counter(leaf, "cpu.stat", "throttled_usec ")?,
            pids_denied: counter(leaf, "pids.events", "max ")?,
            usage,
        })
    }

    fn verify(&self, pid: i32) -> bool {
        self.boundary
            .controls()
            .is_ok_and(|actual| actual == *self.expected)
            && self
                .boundary
                .leaf
                .parent()
                .is_some_and(|p| host::enough(p, 2 << 30))
            && Pid::from_raw(pid).is_some_and(|p| getpgid(Some(p)) == Ok(p))
    }

    fn terminate(&self) -> bool {
        self.boundary.terminate()
    }
}

enum Action {
    Before,
    Release(i32, UnixStream, (u64, u64)),
    Drained,
    Output(Sender<bool>),
    Halt(Stop),
}

type Command = (Action, Sender<Reading>);

pub(in crate::experiment) struct Watch {
    request: Sender<Command>,
    pub stopped: Arc<AtomicBool>,
}

impl Watch {
    pub fn before(&self) -> Result<Reading> {
        self.issue(Action::Before)
    }

    pub fn release(&self, pid: i32, gate: UnixStream, before: &Reading) -> Result<Reading> {
        self.issue(Action::Release(pid, gate, before.storage()))
    }

    pub fn drained(&self) -> Result<Reading> {
        // The last Go thread can still be leaving the task counter after
        // the leader was reaped. No other process may remain. The same
        // watchdog and deadline stay in force during this handoff.
        loop {
            let reading = self.issue(Action::Drained)?;

            if reading.usage.empty() {
                return Ok(reading);
            }

            std::thread::park_timeout(Duration::from_millis(1));
        }
    }

    // An expected overrun must leave the watchdog supervising reaping,
    // final counters and owner loss. A failed request is a separate fault.
    pub fn output(&self) -> Result<OutputRequest> {
        let (report, result) = mpsc::channel();
        let at = self.issue(Action::Output(report))?;
        let sent = result.recv().map_err(|_| Error::Lost)?;
        Ok(OutputRequest { at, sent })
    }

    pub fn halt(&self, stop: Stop) {
        let _ = self.issue(Action::Halt(stop));
    }

    fn issue(&self, action: Action) -> Result<Reading> {
        let (send, read) = mpsc::channel();
        self.request.send((action, send)).map_err(|_| Error::Lost)?;
        read.recv().map_err(|_| Error::Lost)
    }
}

pub(in crate::experiment) struct Trip {
    pub reason: Stop,
    pub reading: Option<Reading>,
    pub sent: bool,
}

pub(in crate::experiment) struct Timer<'a> {
    pub surface: &'a dyn Surface,
    pub owner: &'a UnixStream,
    pub cancel: &'a AtomicBool,
    pub start: Instant,
    pub budget: Budget,
    pub tick: Duration,
    pub gate_sends: Option<&'a AtomicUsize>,
}

impl Timer<'_> {
    pub fn supervise<E>(
        &self,
        work: impl FnOnce(&Watch) -> std::result::Result<(), E>,
    ) -> (std::result::Result<(), E>, Option<Trip>) {
        std::thread::scope(|scope| {
            let (request, rx) = mpsc::channel();
            let watch = Watch {
                request,
                stopped: Arc::default(),
            };
            let cancel = watch.stopped.clone();
            let timer = scope.spawn(move || self.run(rx, &cancel));
            let result = work(&watch);
            drop(watch);
            let trip = timer.join().unwrap_or_else(|_| {
                Some(Trip {
                    reason: Stop::Counters,
                    reading: None,
                    sent: self.surface.terminate(),
                })
            });
            (result, trip)
        })
    }

    fn run(&self, rx: Receiver<Command>, stopped: &AtomicBool) -> Option<Trip> {
        let mut previous = None;
        let mut observed = None;
        let interval = || self.tick.min(self.remaining());
        let result = service(&rx, interval, |request| {
            let action = request.as_ref().map(|(a, _)| a);

            if let Some(Action::Halt(reason)) = action {
                return Err(if connected(self.owner) {
                    *reason
                } else {
                    Stop::Owner
                });
            }

            if let Some(Action::Release(pid, ..)) = action
                && !self.surface.verify(*pid)
            {
                return Err(Stop::Counters);
            }

            observed = self.surface.sample(self.start).ok();
            let current = observed.as_mut().ok_or(Stop::Counters)?;
            let gate = matches!(action, Some(Action::Before | Action::Release(..)));
            self.budget.check(
                previous.as_ref(),
                Some(current),
                gate,
                self.cancel.load(Ordering::Acquire),
            )?;

            if !connected(self.owner) {
                return Err(Stop::Owner);
            }

            self.budget
                .reply(current, self.surface.elapsed(self.start), |at| {
                    if self.cancel.load(Ordering::Acquire) {
                        return Err(Stop::Cancelled);
                    }

                    if let Some((action, reply)) = request {
                        respond(action, at, self.gate_sends, self.surface)?;
                        reply.send(at.clone()).map_err(|_| Stop::Cancelled)?;
                    }

                    Ok(())
                })?;

            previous = Some(current.clone());
            Ok(())
        });
        let reason = result.err()?;
        let sent = self.surface.terminate();
        stopped.store(true, Ordering::Release);

        // A stop request alone is never cleanup. Reject pending gates and
        // repeat through the same open descriptor until the reaper is done.
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(command) => drop(command),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if !self
                        .surface
                        .sample(self.start)
                        .is_ok_and(|s| s.usage.empty())
                    {
                        self.surface.terminate();
                    }
                }
            }
        }

        Some(Trip {
            reason,
            reading: observed,
            sent,
        })
    }

    fn remaining(&self) -> Duration {
        self.surface
            .elapsed(self.start)
            .map_or(Duration::ZERO, |elapsed| {
                Duration::from_micros(self.budget.wall_us).saturating_sub(elapsed)
            })
    }
}

fn respond(
    action: Action,
    current: &Reading,
    gate_sends: Option<&AtomicUsize>,
    surface: &dyn Surface,
) -> std::result::Result<(), Stop> {
    match action {
        Action::Release(pid, gate, storage)
            if current.usage.live(pid) && current.storage() == storage =>
        {
            let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;

            if send(&gate, b"+", flags) == Ok(1) {
                // The pipe test observes the syscall independently of the
                // controller's reply and save. Never block the watchdog.
                if let Some(count) = gate_sends {
                    count.fetch_add(1, Ordering::Release);
                }

                return Ok(());
            }
        }
        Action::Before if current.usage.empty() => return Ok(()),
        Action::Drained if current.usage.members.is_empty() => return Ok(()),
        Action::Output(result) => return result.send(surface.terminate()).map_err(|_| Stop::Io),
        _ => {}
    }

    Err(Stop::Counters)
}

pub(in crate::experiment) fn connected(socket: &UnixStream) -> bool {
    let mut fds = [PollFd::new(socket, PollFlags::RDHUP)];
    poll(&mut fds, Some(&Timespec::default())) == Ok(0)
}

/// Both guards run all gate writes on the independent sampler. Disconnection
/// retires it only after the supervising side has finished with the children.
pub(in crate::experiment) fn service<T, E>(
    requests: &Receiver<T>,
    interval: impl Fn() -> Duration,
    mut sample: impl FnMut(Option<T>) -> std::result::Result<(), E>,
) -> std::result::Result<(), E> {
    loop {
        match requests.recv_timeout(interval()) {
            Ok(action) => sample(Some(action))?,
            Err(RecvTimeoutError::Timeout) => sample(None)?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}
