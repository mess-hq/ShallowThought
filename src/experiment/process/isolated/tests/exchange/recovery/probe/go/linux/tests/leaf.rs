//! Inject readings, but verify and stop the actual helper through its pidfd.

use std::sync::atomic::AtomicU64;

use rustix::process::{Pid, PidfdFlags, Signal, getpgid, pidfd_open, pidfd_send_signal};

use super::*;
use timer::Surface;

pub(super) struct FakeLeaf {
    pub(super) cut: Cut,
    live: Mutex<Option<(i32, OwnedFd)>>,
    cpu: AtomicU64,
}

impl FakeLeaf {
    pub(super) fn new(cut: Cut) -> Self {
        Self {
            cut,
            live: Mutex::default(),
            cpu: AtomicU64::new(0),
        }
    }

    pub(super) fn charge(&self, cpu_us: u64) {
        self.cpu.store(cpu_us, Ordering::Release);
    }

    pub(super) fn drained(&self) {
        self.live.lock().unwrap().take();
    }
}

impl Surface for FakeLeaf {
    fn elapsed(&self, start: Instant) -> crate::experiment::process::go::Result<Duration> {
        Ok(start.elapsed())
    }

    fn sample(&self, start: Instant) -> io::Result<Reading> {
        let mut reading = Reading::default();
        reading.usage.wall_us = start.elapsed().as_micros() as u64;
        reading.usage.cpu_us = self.cpu.load(Ordering::Acquire);
        reading.usage.peak_tasks = 1;

        if let Some((pid, _)) = &*self.live.lock().unwrap() {
            if self.cut == Cut::Counter {
                return Err(io::Error::other("injected missing usage_usec"));
            }

            reading.usage.populated = 1;
            reading.usage.members = vec![*pid];
            reading.usage.tasks = 1;
        }

        Ok(reading)
    }

    fn verify(&self, group: i32) -> bool {
        let pid = Pid::from_raw(group).unwrap();
        assert_eq!(getpgid(Some(pid)), Ok(pid));
        let fd = pidfd_open(pid, PidfdFlags::empty()).unwrap();
        *self.live.lock().unwrap() = Some((group, fd));
        true
    }

    fn terminate(&self) -> bool {
        self.live
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(_, fd)| pidfd_send_signal(fd, Signal::KILL).is_ok())
    }
}
