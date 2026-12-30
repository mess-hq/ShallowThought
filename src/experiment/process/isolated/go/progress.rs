//! A later checkpoint may add facts. Never erase a release, exec,
//! observation or a previously charged tool while waiting for a receipt.

use super::{Reading, Row, Step, Stop};
use crate::experiment::controls::{Pins, Request};

impl Row {
    /// The two tools share one counter. A lost link receipt cannot erase
    /// the successful compiler or the cost already witnessed at release.
    pub fn latest_reading(&self) -> Option<&Reading> {
        self.steps
            .iter()
            .flat_map(|s| [Some(&s.before), s.released.as_ref(), s.after.as_ref()])
            .flatten()
            .chain(self.intervention.as_ref())
            .chain(self.output_request.as_ref().map(|r| &r.at))
            .chain(self.final_reading.as_ref())
            .max_by_key(|r| (r.usage.wall_us, r.usage.cpu_us))
    }

    /// The guard and owner use one grant origin. Instant can contribute
    /// a sub-millisecond remainder when the UTC reading was rounded down.
    pub fn observed_within(&self, intent_us: u64, at_us: u64) -> bool {
        let wall = self.latest_reading().map_or(0, |r| r.usage.wall_us);
        (intent_us..=at_us).contains(&self.since_us)
            && self
                .since_us
                .checked_add(wall)
                .is_some_and(|end| end <= at_us.saturating_add(999))
            && wall / 1000 <= (at_us - intent_us) / 1000
    }

    pub fn belongs(&self, request: Request<'_>, pins: &Pins) -> bool {
        self.attempt == request.attempt
            && self.input_sha256.as_deref() == request.input_sha256
            && self.bounded(request.input_sha256.is_none(), pins)
    }

    pub fn bounded(&self, build: bool, pins: &Pins) -> bool {
        let limits = if build { pins.build } else { pins.run };
        self.receipt.is_none()
            && self.steps.len() <= if build { 2 } else { 1 }
            && self
                .steps
                .iter()
                .map(|s| s.stdout.len() as u64)
                .sum::<u64>()
                <= limits.stdout_bytes.get()
            && self
                .steps
                .iter()
                .map(|s| s.stderr.len() as u64)
                .sum::<u64>()
                <= limits.stderr_bytes.get()
            && serde_json::to_vec(self).is_ok_and(|bytes| bytes.len() <= 64 * 1024)
    }

    pub fn extends(&self, earlier: &Self) -> bool {
        if earlier.final_reading.is_some() {
            return self == earlier;
        }

        self.attempt == earlier.attempt
            && self.input_sha256 == earlier.input_sha256
            && self.since_us == earlier.since_us
            && self.tree == earlier.tree
            && self.applied == earlier.applied
            && self.steps.len() >= earlier.steps.len()
            && (keeps(&self.stop, &earlier.stop) || self.final_budget_stop(earlier))
            && keeps(&self.output_request, &earlier.output_request)
            && keeps(&self.intervention, &earlier.intervention)
            && keeps(&self.kill_sent, &earlier.kill_sent)
            && self
                .steps
                .iter()
                .zip(&earlier.steps)
                .all(|(new, old)| new.extends(old))
    }

    // A phase can exhaust its budget while the drain waits for an ACK.
    // The final verifier derives the budget fault from the counters. Only
    // its precedence changes. Both the request and the capture must agree.
    fn final_budget_stop(&self, earlier: &Self) -> bool {
        earlier.stop == Some(Stop::Output)
            && earlier
                .steps
                .last()
                .is_some_and(|step| step.truncated && step.capture.is_some())
            && self.steps == earlier.steps
            && self.output_request == earlier.output_request
            && self.disposed()
            && matches!(
                self.stop,
                Some(Stop::Cpu | Stop::Wall | Stop::Memory | Stop::Tasks | Stop::Scratch)
            )
    }
}

impl Step {
    fn extends(&self, old: &Self) -> bool {
        self.attempt == old.attempt
            && self.program == old.program
            && self.staged_sha256 == old.staged_sha256
            && self.object_sha256 == old.object_sha256
            && self.before == old.before
            && keeps(&self.left, &old.left)
            && keeps(&self.spawned, &old.spawned)
            && keeps(&self.released, &old.released)
            && keeps(&self.executed_sha256, &old.executed_sha256)
            && (!old.started || self.started)
            && (!old.spawn_failed || self.spawn_failed)
            && keeps(&self.reaped, &old.reaped)
            && keeps(&self.after, &old.after)
            && keeps(&self.product, &old.product)
            && keeps(&self.capture, &old.capture)
            && (old.capture.is_none()
                || (self.stdout == old.stdout
                    && self.stderr == old.stderr
                    && self.truncated == old.truncated
                    && self.stdout_discarded == old.stdout_discarded
                    && self.stderr_discarded == old.stderr_discarded
                    && self.cleanup_us == old.cleanup_us))
    }
}

fn keeps<T: PartialEq>(current: &Option<T>, previous: &Option<T>) -> bool {
    previous.is_none() || current == previous
}
