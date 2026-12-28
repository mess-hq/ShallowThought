//! The sampler owns the only launch and release writes. A reply acknowledges
//! an action already taken, never a permission the observer can spend later.
//! Nothing here waits for SQLite, a child handshake or evidence persistence.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Point {
    Arm,
    Admission,
    Release,
    Released,
    Before,
    After,
    Advance,
    Poll,
    Final,
}

pub(super) trait Surface: Sync {
    fn verify(&self, group: i32, case: Case) -> io::Result<()>;
    fn sample(&self, start: Instant, point: Point) -> io::Result<Sample>;
    fn stop(&self) -> bool;

    fn elapsed(&self, start: Instant) -> Duration {
        start.elapsed()
    }
}

pub(super) enum Action {
    Dispatch,
    Release(i32),
    Memory(i32),
    Finish(i32),
    Cancel,
}

type Request = (Action, Sender<()>);

pub(super) struct Watch(Sender<Request>);

impl Watch {
    pub fn issue(&self, action: Action) -> Observed {
        let (reply, confirmation) = mpsc::channel();
        self.0.send((action, reply)).map_err(|_| Stage::Watchdog)?;
        confirmation.recv().map_err(|_| Stage::Watchdog)
    }

    pub fn cancel(&self) {
        let _ = self.issue(Action::Cancel);
    }
}

struct Trip(Cause, Option<Sample>);

pub(super) struct Watchdog<'a> {
    pub surface: &'a dyn Surface,
    pub gates: process::Gates,
    pub start: Instant,
    pub log: &'a Log,
}

impl Watchdog<'_> {
    pub fn supervise(self, work: impl FnOnce(&Watch) -> Observed) -> Observed {
        std::thread::scope(|scope| {
            let (send, requests) = mpsc::channel();
            let timer = scope.spawn(move || self.run(requests));
            let watch = Watch(send);
            let result = work(&watch);

            if result.is_err() {
                watch.cancel();
            }

            // Keep the timer alive through the wait for the last child.
            drop(watch);
            let watched = timer.join().map_err(|_| Stage::Watchdog)?;
            result.and(watched)
        })
    }

    fn run(self, requests: Receiver<Request>) -> Observed {
        let Err(Trip(cause, sample)) = self.active(&requests) else {
            return Ok(());
        };

        // Reject every future request. EOF also closes the gate on a late
        // spawn if the first kill raced admission into a still empty leaf.
        self.gates.close();
        let sent = self.log.stop(cause, sample, || self.surface.stop());

        self.keep_deadline(requests, sent);

        if sent && matches!(cause, Cause::Cpu | Cause::Wall) {
            Ok(())
        } else {
            Err(Stage::Watchdog)
        }
    }

    fn active(&self, requests: &Receiver<Request>) -> std::result::Result<(), Trip> {
        let fresh = self.read(Point::Arm)?;

        if !fresh.fresh() {
            return Err(Trip(Cause::ReadFailed, Some(fresh)));
        }

        self.log.record(Event::Armed(fresh));

        service(
            requests,
            || self.remaining().min(Duration::from_millis(5)),
            |request| {
                if let Some((action, reply)) = request {
                    self.act(action)?;
                    reply.send(()).map_err(|_| Trip(Cause::Cancelled, None))?;
                } else {
                    self.read(Point::Poll)?;
                }

                Ok(())
            },
        )
    }

    fn act(&self, action: Action) -> std::result::Result<(), Trip> {
        let (point, group, event) = match action {
            Action::Dispatch => (Point::Admission, None, Event::Dispatched),
            Action::Release(pid) => (Point::Release, Some(pid), Event::Released),
            Action::Memory(pid) => (Point::Advance, Some(pid), Event::MemoryStep),
            Action::Finish(pid) => (Point::Advance, Some(pid), Event::Finish),
            Action::Cancel => return Err(Trip(Cause::Cancelled, None)),
        };

        let sample = self.read(point)?;

        if group.map_or_else(|| !sample.fresh(), |pid| !sample.live(pid))
            || sample.memory_events_local != MemoryEvents::default()
            || (matches!(action, Action::Memory(_)) && sample.memory_peak >= LOWER)
        {
            return Err(Trip(Cause::ReadFailed, Some(sample)));
        }

        if !self.log.try_gate(|| self.gates.send(action)) {
            return Err(Trip(Cause::Cancelled, None));
        }

        self.log.record(event);

        if point == Point::Release {
            self.read(Point::Released)?;
        }

        Ok(())
    }

    fn read(&self, point: Point) -> std::result::Result<Sample, Trip> {
        if self.log.failed() {
            return Err(Trip(Cause::Cancelled, None));
        }

        let sample = self
            .surface
            .sample(self.start, point)
            .map_err(|_| Trip(Cause::ReadFailed, None))?;

        if sample.wall_us >= STOP_WALL || self.remaining().is_zero() {
            return Err(Trip(Cause::Wall, Some(sample)));
        }

        if sample.cpu_us >= STOP_CPU {
            return Err(Trip(Cause::Cpu, Some(sample)));
        }

        Ok(sample)
    }

    fn remaining(&self) -> Duration {
        Duration::from_micros(STOP_WALL).saturating_sub(self.surface.elapsed(self.start))
    }

    fn keep_deadline(&self, requests: Receiver<Request>, sent: bool) {
        // A stop request is not confirmation of exit. Keep rejecting all
        // gates until reaping. If the leaf has not drained by the wall
        // deadline (or shortly after a wall stop), use the original fd again.
        let grace = Duration::from_millis(50);
        let deadline = Instant::now() + self.remaining().max(grace);

        loop {
            match requests.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok((_, reply)) => drop(reply),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
            }
        }

        let sample = self.surface.sample(self.start, Point::Poll).ok();

        if !sent || !sample.as_ref().is_some_and(Sample::empty) {
            self.log.stop(Cause::Wall, sample, || self.surface.stop());
        }

        // The final counters and ECHILD, never the stop write, settle cleanup.
        for (_, reply) in requests {
            drop(reply);
        }
    }
}

/// Both guards run all gate writes on the independent sampler. Disconnection
/// retires it only after the supervising side has finished with the children.
pub(in super::super) fn service<T, E>(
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
