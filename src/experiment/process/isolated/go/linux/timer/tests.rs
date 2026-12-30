//! A queued release exercises the watchdog's actual socket write. No fork,
//! process group or executable is involved.

use super::*;

struct Paused {
    grant_us: Option<u64>,
}

impl Surface for Paused {
    fn elapsed(&self, _: Instant) -> Result<Duration> {
        let origin = Origin {
            issued_ms: 0,
            issued_tick: 0,
        };
        policy::phase_elapsed(
            Duration::from_millis(410),
            Some((origin, 2_500_000)),
            |_| self.grant_us.ok_or(Error::Lost),
        )
    }

    fn sample(&self, _: Instant) -> io::Result<Reading> {
        let mut reading = Reading::default();
        reading.usage.wall_us = 450_000;
        reading.usage.members.push(51);
        reading.usage.populated = 1;
        reading.usage.tasks = 1;
        reading.usage.peak_tasks = 1;
        Ok(reading)
    }

    fn verify(&self, pid: i32) -> bool {
        pid == 51
    }

    fn terminate(&self) -> bool {
        true
    }
}

#[test]
fn the_secondary_deadline_gate_controls_the_only_release_write() -> Result<()> {
    let budget = Policy::proposed().budget_until(false, 2_500_000, 3000)?;

    for (grant_us, expected) in [
        (Some(2_999_999), None),
        (Some(3_000_000), Some(Stop::Wall)),
        (Some(3_010_000), Some(Stop::Wall)),
        (None, Some(Stop::Counters)),
    ] {
        let (owner, _peer) = UnixStream::pair()?;
        let (gate, mut child) = UnixStream::pair()?;
        let count = AtomicUsize::new(0);
        let timer = Timer {
            surface: &Paused { grant_us },
            owner: &owner,
            cancel: &AtomicBool::new(false),
            start: Instant::now(),
            budget,
            tick: Duration::from_millis(5),
            gate_sends: Some(&count),
        };
        let (request, rx) = mpsc::channel();
        let (reply, result) = mpsc::channel();
        request
            .send((Action::Release(51, gate, (0, 0)), reply))
            .map_err(|_| Error::Lost)?;
        drop(request);
        let trip = timer.run(rx, &AtomicBool::new(false));
        let mut bytes = Vec::new();
        child.read_to_end(&mut bytes)?;
        assert_eq!(trip.as_ref().map(|t| t.reason), expected);
        assert_eq!(bytes.len(), count.load(Ordering::Acquire));

        if let Some(trip) = trip {
            assert!(bytes.is_empty() && result.recv().is_err());

            if trip.reason == Stop::Wall {
                assert_eq!(
                    trip.reading.unwrap().usage.wall_us,
                    grant_us.unwrap() - 2_500_000
                );
            }
        } else {
            assert_eq!(bytes, b"+");
            assert_eq!(result.recv().unwrap().usage.wall_us, 499_999);
        }
    }

    Ok(())
}
