//! A scan has its own wall deadline inside the grant. The owner
//! records even failed starts and never scores an unsettled child.

use std::time::Instant;

use super::*;
use crate::experiment::process::{Capture, Local, Status};
use collector::{Scan, scan_deadline};
use evidence::Collection;

impl Job {
    pub(super) fn collect(
        &self,
        collector: &dyn Collect,
        intent: &Intent,
        bytes: &[u8],
    ) -> Result<()> {
        let end = (intent.at_us + self.terms.setup.scan_ms() * 1000).min(self.terms.window_us());
        let window = intent.at_us..end;
        let expired = || !window.contains(&self.now());

        let scan = if self.signals.cancelled.load(Ordering::Acquire) {
            Scan::Unstarted(Status::Cancelled)
        } else if let Some(until) = scan_deadline(&window, || self.now(), Instant::now) {
            match Local::in_dir(
                &self.signals.cancelled,
                until,
                self.lock.dir(),
                std::ffi::OsStr::new(""),
            ) {
                Ok(local) => collector.scan(bytes, local.with_expiry(&expired)),
                Err(error) => Scan::Unstarted(error.into()),
            }
        } else {
            Scan::Unstarted(Status::Timeout)
        };

        let at_us = self.now();

        let (started, capture, measurement) = match scan {
            Scan::Settled(capture) => (true, capture, None),
            Scan::Measured(capture, observation) => (true, capture, Some(observation)),
            Scan::Unstarted(reason) => (false, Capture::stopped(reason), None),
            Scan::Unsettled(partial) => {
                self.loss(intent, Cause::LostCollector(partial), at_us)?;
                return Err(Failure::Missing);
            }
        };

        // The closing walk belongs to the whole grant, outside the
        // per-child window. A lost walk leaves an outstanding intent.
        let recheck = if matches!(&self.terms.setup, Plan::Poll(_))
            && started
            && capture.status == Status::Exit(0)
            && poll::completes_block(bytes)?
        {
            Some(evidence::TreeCheck {
                scan_end_us: at_us,
                matched: collector.intact(),
            })
        } else {
            None
        };

        let at_us = if recheck.is_some() { self.now() } else { at_us };
        self.update(|run| {
            let current = pending(run, intent)?;
            current.receipt = Some(Receipt {
                at_us,
                outcome: Outcome::Scan(Box::new(Collection {
                    started,
                    capture,
                    measurement,
                    recheck,
                })),
            });
            Ok(())
        })
    }
}
