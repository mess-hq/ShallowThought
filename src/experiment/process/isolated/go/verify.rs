//! Rebuild one v1 record from the guard's observations. The checker
//! independently verifies the assignment, artifact and captured answers.

use super::{
    Budget, Candidate, Capture, Error, Exit, Reading, Result, Row, Step, Stop, Trace, ensure,
};
use crate::experiment::{
    controls::{Pins, Request},
    execution::{Cleanup, Observation, Phase, Record, Status, Subject},
};

impl Row {
    pub fn record(
        &self,
        candidate: &Candidate,
        pins: &Pins,
        request: Request<'_>,
    ) -> Result<Vec<u8>> {
        self.record_until(candidate, pins, request, candidate.policy.outer_ms)
    }

    pub fn record_until(
        &self,
        candidate: &Candidate,
        pins: &Pins,
        request: Request<'_>,
        window_ms: u64,
    ) -> Result<Vec<u8>> {
        let build = request.input_sha256.is_none();
        let policy = &candidate.policy;
        let budget = policy.budget_until(build, self.since_us, window_ms)?;
        let limits = budget.limits;
        ensure(
            self.since_us < policy.outer_ms * 1000
                && self.attempt == request.attempt
                && self.input_sha256.as_deref() == request.input_sha256
                && self.receipt.is_none()
                && self.unexpected_children.is_empty()
                && self.applied.as_ref() == Some(&policy.applied(&limits))
                && self.disposed()
                && self.captured(Trace::Bounded)
                && !self.steps.is_empty()
                && self.steps.len() <= if build { 2 } else { 1 },
        )?;
        let last = self.final_reading.as_ref().ok_or(Error::Damaged)?;
        self.verify_steps(candidate, &budget, request.artifact)?;
        self.verify_stop(&budget, last)?;
        let (status, code) = self.status()?;

        let artifact_sha256 = if build && self.complete() {
            let [_, link] = self.steps.as_slice() else {
                return Err(Error::Damaged);
            };
            let linked = link.product.as_ref().ok_or(Error::Damaged)?;
            ensure(linked.valid_for("link"))?;
            Some(linked.sha256.clone())
        } else {
            request.artifact.map(str::to_owned)
        };

        let subject = Subject {
            phase: if build { Phase::Build } else { Phase::Run },
            mode: pins.mode,
            attempt: self.attempt.clone(),
            source_sha256: request.source_sha256.into(),
            artifact_sha256,
            input_sha256: self.input_sha256.clone(),
            runner: pins.runner.clone(),
            toolchain: pins.toolchain.clone(),
            policy: pins.policy.clone(),
            limits,
        };
        let observation = Observation {
            status,
            code,
            truncated: self.steps.iter().any(|s| s.truncated),
            stdout: self
                .steps
                .iter()
                .flat_map(|s| s.stdout.iter().copied())
                .collect(),
            stderr: self
                .steps
                .iter()
                .flat_map(|s| s.stderr.iter().copied())
                .collect(),
            elapsed_ms: last.usage.wall_us / 1000,
            cpu_ms: Some(last.usage.cpu_us / 1000),
            peak_bytes: Some(last.usage.memory_peak),
            cleanup: Cleanup::Confirmed,
        };
        ensure(limits.fit(&observation.stdout, &observation.stderr))?;
        Ok(Record::new(subject, observation).encode()?)
    }

    /// A checkpoint can end before dispatch, during the live launch or
    /// after a tool was reaped. Never count an image from a different grant.
    pub fn verify_progress(
        &self,
        candidate: &Candidate,
        pins: &Pins,
        request: Request<'_>,
        window_ms: u64,
    ) -> Result<()> {
        ensure(self.belongs(request, pins))?;

        if self.final_reading.is_some() {
            return self
                .record_until(candidate, pins, request, window_ms)
                .map(|_| ());
        }

        let policy = &candidate.policy;
        let budget =
            policy.budget_until(request.input_sha256.is_none(), self.since_us, window_ms)?;
        ensure(
            self.applied.as_ref() == Some(&policy.applied(&budget.limits))
                && self.unexpected_children.is_empty()
                && self.intervention.is_none()
                && self.kill_sent.is_none()
                && self.stop
                    == self
                        .steps
                        .last()
                        .filter(|s| s.truncated)
                        .map(|_| Stop::Output)
                && !self.no_children
                && !self.leaf_removed
                && !self.unmounted
                && !self.tree_removed,
        )?;
        self.steps_until(candidate, &budget, request.artifact, true)?;

        // A live output stop is journaled before the two pipes are drained.
        // The watchdog's intervention is published only with the final reading.
        if let Some(output) = &self.output_request {
            let step = self.steps.last().ok_or(Error::Damaged)?;
            let release = step.released.as_ref().ok_or(Error::Damaged)?;
            let pid = step.spawned.ok_or(Error::Damaged)?;
            ensure(
                step.started
                    && output.at.follows(release)
                    && (output.at.usage.live(pid) || output.at.usage.empty())
                    && step
                        .after
                        .as_ref()
                        .is_none_or(|after| step.truncated && after.follows(&output.at)),
            )?;
        }

        Ok(())
    }

    pub(super) fn verify_steps(
        &self,
        c: &Candidate,
        budget: &Budget,
        artifact: Option<&str>,
    ) -> Result<()> {
        self.steps_until(c, budget, artifact, false)
    }

    fn steps_until(
        &self,
        c: &Candidate,
        budget: &Budget,
        artifact: Option<&str>,
        pending: bool,
    ) -> Result<()> {
        let mut previous = None;
        let mut stdout = 0;
        let mut stderr = 0;

        for (i, step) in self.steps.iter().enumerate() {
            let (name, sha) = match (self.input_sha256.as_ref(), artifact, i) {
                (None, None, 0) => ("compile", c.compiler_sha256.as_str()),
                (None, None, 1) => {
                    let compiler = &self.steps[0];
                    let archive = compiler.product.as_ref().ok_or(Error::Damaged)?;
                    ensure(
                        compiler.reaped == Some(Exit::Code(0))
                            && !compiler.truncated
                            && archive.valid_for("compile")
                            && step.object_sha256.as_ref() == Some(&archive.sha256),
                    )?;
                    ("link", c.linker_sha256.as_str())
                }
                (Some(_), Some(sha), 0) => ("artifact", sha),
                _ => return Err(Error::Damaged),
            };

            let open = pending && i + 1 == self.steps.len() && step.after.is_none();
            ensure(
                step.program == name
                    && step.attempt == self.attempt
                    && step.staged_sha256 == sha
                    && step.product.as_ref().is_none_or(|product| {
                        name != "artifact"
                            && product.valid_for(name)
                            && step.reaped == Some(Exit::Code(0))
                            && !step.truncated
                    })
                    && (step.executed_sha256.as_deref() == Some(sha)
                        || (open && step.executed_sha256.is_none()))
                    && (i == 1) == step.object_sha256.is_some(),
            )?;
            step.before_launch(budget, previous)?;

            if open {
                return step.pending(budget);
            }

            step.verify(budget)?;
            previous = step.after.as_ref();
            stdout += step.stdout.len() as u64;
            stderr += step.stderr.len() as u64;
            let cut = step.stdout_discarded > 0 || step.stderr_discarded > 0;
            ensure(
                step.truncated == cut
                    && step.capture
                        == Some(if !cut {
                            Capture::Complete
                        } else if self.output_request.is_some() {
                            Capture::BeforeReap
                        } else {
                            Capture::FinalDrain
                        })
                    && (step.stdout_discarded == 0 || stdout == budget.limits.stdout_bytes.get())
                    && (step.stderr_discarded == 0 || stderr == budget.limits.stderr_bytes.get()),
            )?;
        }

        Ok(())
    }

    fn verify_stop(&self, budget: &Budget, last: &Reading) -> Result<()> {
        let step = self.steps.last().ok_or(Error::Damaged)?;
        let after = step.after.as_ref().ok_or(Error::Damaged)?;
        let released = step.released.as_ref().ok_or(Error::Damaged)?;
        let pid = step.spawned.ok_or(Error::Damaged)?;
        ensure(last.follows(after) && last.storage() == after.storage())?;

        if let Some(output) = &self.output_request {
            ensure(
                output.sent
                    && step.truncated
                    && output.at.follows(released)
                    && (output.at.usage.live(pid) || output.at.usage.empty())
                    && after.follows(&output.at),
            )?;
        }

        if let Some(trip) = &self.intervention {
            // A successful budget check cannot justify sending a kill, even
            // if the process later exits normally and both EOFs are present.
            let reason = budget
                .check(None, Some(trip), false, false)
                .err()
                .ok_or(Error::Damaged)?;
            ensure(
                self.kill_sent == Some(true)
                    && trip.follows(released)
                    // A trip with a live member precedes the empty post-wait reading.
                    // An already empty leaf can still accumulate late counter charges.
                    && (trip.usage.empty() || (trip.usage.live(pid) && after.follows(trip)))
                    && last.follows(trip)
                    && self.stop == Some(reason),
            )?;
        } else {
            ensure(self.kill_sent.is_none())?;
        }

        let fault = budget.check(Some(after), Some(last), false, false).err();
        let expected = fault.or_else(|| step.truncated.then_some(Stop::Output));
        ensure(self.stop == expected && self.stop != Some(Stop::Counters))
    }

    fn status(&self) -> Result<(Status, Option<u32>)> {
        let status = match self.stop {
            None => {
                return match self.last_exit() {
                    Some(Exit::Code(n)) if n >= 0 => Ok((Status::Exit, Some(n as u32))),
                    Some(Exit::Signal(n)) if n > 0 => Ok((Status::Signal, Some(n as u32))),
                    _ => Err(Error::Damaged),
                };
            }
            Some(Stop::Cpu | Stop::Tasks | Stop::Scratch | Stop::Memory) => Status::ResourceLimit,
            Some(Stop::Wall) => Status::Timeout,
            Some(Stop::Output) => Status::OutputLimit,
            _ => return Err(Error::Held),
        };

        Ok((status, None))
    }
}

impl Step {
    fn before_launch(&self, budget: &Budget, previous: Option<&Reading>) -> Result<()> {
        let start = &self.before;
        ensure(
            !self.spawn_failed
                && start.usage.empty()
                && previous.map_or_else(
                    || start.fresh() && start.storage() == (0, 0),
                    |p| p.storage() == start.storage(),
                )
                && budget.check(previous, Some(start), true, false).is_ok(),
        )
    }

    fn release_witness(&self, budget: &Budget) -> Result<&Reading> {
        let pid = self.spawned.ok_or(Error::Damaged)?;
        let release = self.released.as_ref().ok_or(Error::Damaged)?;
        ensure(
            pid > 0
                && release.usage.live(pid)
                && budget
                    .check(Some(&self.before), Some(release), true, false)
                    .is_ok()
                && self.left == Some(budget.balance(release))
                && self.before.storage() == release.storage(),
        )?;
        Ok(release)
    }

    /// Exec is witnessed while the new image is stopped. The Started
    /// acknowledgement comes later, so losing it cannot erase that charge.
    fn pending(&self, budget: &Budget) -> Result<()> {
        ensure(
            self.product.is_none()
                && self.reaped.is_none()
                && self.capture.is_none()
                && self.cleanup_us == 0
                && self.stdout.is_empty()
                && self.stderr.is_empty()
                && !self.truncated
                && self.stdout_discarded == 0
                && self.stderr_discarded == 0
                && self.spawned.is_none_or(|pid| pid > 0),
        )?;

        if self.released.is_none() {
            return ensure(self.left.is_none() && self.executed_sha256.is_none() && !self.started);
        }

        self.release_witness(budget)?;
        ensure(!self.started || self.executed_sha256.is_some())
    }

    fn verify(&self, budget: &Budget) -> Result<()> {
        let release = self.release_witness(budget)?;
        let after = self.after.as_ref().ok_or(Error::Damaged)?;
        ensure(
            self.started
                && matches!(
                    self.reaped,
                    Some(Exit::Code(0..=255) | Exit::Signal(1..=64))
                )
                && after.usage.empty()
                && after.follows(release)
                && after.usage.cpu_us > self.before.usage.cpu_us
                && after.usage.memory_peak > 0
                && self.cleanup_us <= after.usage.wall_us.saturating_sub(release.usage.wall_us),
        )
    }
}
