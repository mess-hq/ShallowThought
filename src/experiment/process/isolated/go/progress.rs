//! A later checkpoint may add facts. Never erase a release, exec,
//! observation or a previously charged tool while waiting for a receipt.

use super::{Row, Step};

impl Row {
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
            && keeps(&self.stop, &earlier.stop)
            && keeps(&self.output_request, &earlier.output_request)
            && keeps(&self.intervention, &earlier.intervention)
            && keeps(&self.kill_sent, &earlier.kill_sent)
            && self
                .steps
                .iter()
                .zip(&earlier.steps)
                .all(|(new, old)| new.extends(old))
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
