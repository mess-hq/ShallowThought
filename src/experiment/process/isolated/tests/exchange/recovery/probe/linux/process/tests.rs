//! Deliver the old armed observation only after the sampler has stopped.
//! There is no scheduling sleep and neither peer ever receives permission.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

struct FirstPoll {
    cause: Cause,
    stops: AtomicUsize,
    interleave: Option<std::sync::Barrier>,
}

impl Surface for FirstPoll {
    fn verify(&self, _: i32, _: Case) -> io::Result<()> {
        unreachable!("no admission")
    }

    fn sample(&self, _: Instant, point: Point) -> io::Result<Sample> {
        if point == Point::Arm {
            return Ok(Sample::default());
        }

        assert_eq!(point, Point::Poll);
        let mut reading = Sample::default();

        match self.cause {
            Cause::ReadFailed => return Err(io::Error::other("lost reading")),
            Cause::Wall => reading.wall_us = STOP_WALL,
            Cause::Cpu => reading.cpu_us = STOP_CPU,
            Cause::Cancelled => unreachable!(),
        }

        Ok(reading)
    }

    fn stop(&self) -> bool {
        self.stops.fetch_add(1, Ordering::Relaxed);

        if let Some(barrier) = &self.interleave {
            barrier.wait();
            barrier.wait();
        }

        true
    }
}

#[test]
fn a_buffered_armed_observation_cannot_authorize_a_late_dispatch() {
    for cause in [Cause::ReadFailed, Cause::Cpu, Cause::Wall] {
        let (owner, mut parent) = UnixStream::pair().unwrap();
        let (fixture, mut child) = UnixStream::pair().unwrap();
        let (log, events) = Log::channel();
        let surface = FirstPoll {
            cause,
            stops: AtomicUsize::new(0),
            interleave: None,
        };
        let watchdog = Watchdog {
            surface: &surface,
            gates: Gates { owner, fixture },
            start: Instant::now(),
            log: &log,
        };
        let result = watchdog.supervise(|watch| {
            let next = || {
                events
                    .recv_timeout(TIMEOUT)
                    .unwrap()
                    .resolve(false)
                    .unwrap()
            };

            let stale = next();
            let stop = next();
            assert!(
                matches!(stop, Event::Stop { cause: actual, sent: true, .. } if cause == actual)
            );
            assert!(matches!(stale, Event::Armed(_)));
            assert_eq!(watch.issue(Action::Dispatch), Err(Stage::Watchdog));
            assert_eq!(watch.issue(Action::Release(41)), Err(Stage::Watchdog));
            assert_eq!(parent.read(&mut [0]).unwrap(), 0);
            assert_eq!(child.read(&mut [0]).unwrap(), 0);
            Err(Stage::Watchdog)
        });

        assert_eq!(result, Err(Stage::Watchdog));
        assert_eq!(surface.stops.load(Ordering::Relaxed), 1);
        assert!(events.try_recv().is_err());
    }
}

#[test]
fn the_stop_request_precedes_a_reap_during_the_control_write() {
    let (owner, _parent) = UnixStream::pair().unwrap();
    let (fixture, _child) = UnixStream::pair().unwrap();
    let (log, events) = Log::channel();
    let surface = FirstPoll {
        cause: Cause::Cpu,
        stops: AtomicUsize::new(0),
        interleave: Some(std::sync::Barrier::new(2)),
    };
    let watchdog = Watchdog {
        surface: &surface,
        gates: Gates { owner, fixture },
        start: Instant::now(),
        log: &log,
    };
    let result = watchdog.supervise(|_| {
        // The child exits after the stop takes effect but before the
        // watchdog is scheduled again to see the write's return value.
        let barrier = surface.interleave.as_ref().unwrap();
        barrier.wait();
        log.record(Event::Reaped {
            group: 41,
            exit: Exit::Signal(9),
        });
        log.record(Event::NoChildren);
        barrier.wait();
        Ok(())
    });
    assert_eq!(result, Ok(()));
    drop(log);
    let ordered: Vec<_> = events
        .into_iter()
        .filter_map(|u| u.resolve(false))
        .collect();
    assert!(matches!(
        ordered.as_slice(),
        [
            Event::Armed(_),
            Event::Stop {
                cause: Cause::Cpu,
                sent: true,
                ..
            },
            Event::Reaped { .. },
            Event::NoChildren
        ]
    ));
}
