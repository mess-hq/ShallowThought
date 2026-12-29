use super::*;
use crate::experiment::execution::diagnostics::{self, Boundary, Component, Diagnostics, Launch};
use crate::experiment::execution::{Cleanup, Observation, Phase, Status, Subject};

impl Row {
    pub(super) fn delivery(
        &self,
        plan: &Plan,
        index: usize,
        artifact: Option<String>,
    ) -> Result<Delivery> {
        let pins = plan.pins();
        let limits = plan.candidate.policy.limits(index);
        let subject = Subject {
            phase: if index == 0 { Phase::Build } else { Phase::Run },
            mode: pins.mode,
            attempt: self.attempt.clone(),
            source_sha256: plan.candidate.policy.fixture_sha256.clone(),
            artifact_sha256: artifact,
            input_sha256: self.input_sha256.clone(),
            runner: pins.runner,
            toolchain: pins.toolchain,
            policy: pins.policy,
            limits,
        };
        let end = self.final_reading.as_ref().ok_or(Error::Damaged)?;
        let launches = self.launches()?;
        let (status, code, reason) = self.ending(launches.is_empty())?;
        let mut observation = Observation::refused(status);
        let mut notes = Diagnostics {
            reason,
            launches,
            ..Diagnostics::default()
        };

        if !notes.launches.is_empty() {
            // The v1 diagnostics exclude a launcher that never reached its
            // image. Preserve the whole leaf charge in final_reading as well.
            let charged = self
                .steps
                .iter()
                .rev()
                .find(|s| s.started)
                .and_then(|s| s.after.as_ref())
                .ok_or(Error::Damaged)?;
            let budget = Budget::new(&plan.candidate.policy, index, self.since_us);
            let wall_ms = std::num::NonZeroU64::new(budget.wall_us / 1000).ok_or(Error::Damaged)?;
            notes.effective = Some(Limits { wall_ms, ..limits });
            notes.boundary = Some(boundary(plan));
            notes.scratch_bytes = Some(end.logical);
            notes.scratch_allocated = Some(end.usage.scratch_used);
            observation = Observation {
                status,
                code,
                cleanup: Cleanup::Confirmed,
                truncated: self.steps.iter().any(|s| s.truncated),
                elapsed_ms: end.usage.wall_us / 1000,
                cpu_ms: Some(charged.usage.cpu_us / 1000),
                peak_bytes: Some(charged.usage.memory_peak),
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
            };
        }

        Ok(Delivery {
            bytes: Record::new(subject, observation).encode()?,
            notes: Notes {
                io: None,
                runner: Some(notes),
            },
        })
    }

    fn launches(&self) -> Result<Vec<Launch>> {
        let mut launches = vec![];

        for (step, delta, _) in self.charges().filter(|(step, _, _)| step.started) {
            let after = &step.after.as_ref().ok_or(Error::Damaged)?.usage;

            let end = match step.reaped.ok_or(Error::Damaged)? {
                Exit::Code(n) => format!("exit {n}"),
                Exit::Signal(n) => format!("signal {n}"),
            };

            launches.push(Launch {
                program: step.program.clone(),
                group: step.spawned.ok_or(Error::Damaged)?,
                reached: Some(true),
                end,
                cleanup_ms: step.cleanup_us / 1000,
                cpu_ms: Some(delta.ok_or(Error::Damaged)? / 1000),
                peak_bytes: Some(after.memory_peak),
            });
        }

        Ok(launches)
    }

    fn ending(&self, none: bool) -> Result<(Status, Option<u32>, Option<String>)> {
        let Some(stop) = self.stop else {
            return match self.last_exit() {
                Some(Exit::Code(n)) if n >= 0 => Ok((Status::Exit, Some(n as u32), None)),
                Some(Exit::Signal(n)) if n > 0 => Ok((Status::Signal, Some(n as u32), None)),
                _ => Err(Error::Damaged),
            };
        };

        let status = match stop {
            Stop::Wall => Status::Timeout,
            Stop::Cancelled => Status::Cancelled,
            _ if none => Status::Unavailable,
            Stop::Cpu | Stop::Memory | Stop::Tasks | Stop::Scratch => Status::ResourceLimit,
            Stop::Output => Status::OutputLimit,
            _ => Status::IoError,
        };

        let reason = (none || status == Status::IoError).then(|| format!("guard stop · {stop:?}"));
        Ok((status, None, reason))
    }
}

fn boundary(plan: &Plan) -> Boundary {
    let simulated = plan.mode == Mode::Simulated;
    let controls = [
        ("wall and cumulative CPU", "monotonic watchdog and cpu.stat"),
        (
            "memory, swap, task and rate ceilings",
            "delegated cgroup v2",
        ),
        (
            "writable scratch",
            "private noexec tmpfs and file accounting",
        ),
        ("stdout and stderr", "bounded phase capture"),
        ("workload identity", "sole membership and exec stop"),
    ];

    Boundary {
        system: Some(plan.candidate.kernel.clone()),
        controls: controls
            .into_iter()
            .map(|(name, how)| diagnostics::Control {
                name: name.into(),
                enforced_by: if simulated { "simulated" } else { how }.into(),
            })
            .collect(),
        components: vec![Component {
            name: "guard".into(),
            sha256: plan.candidate.build.executable_sha256.clone(),
        }],
    }
}
