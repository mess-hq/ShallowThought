//! The native ledger alongside the v1 bytes. Started means the journal
//! acknowledged that group. A fork, release and witnessed exec are separate.

use super::*;
use crate::experiment::execution::diagnostics::{self, Boundary, Component, Diagnostics, Launch};
use crate::experiment::execution::{Cleanup, Observation, Phase, Status, Subject};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Product {
    pub bytes: u64,
    pub sha256: String,
}

impl Product {
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            sha256: digest(bytes),
        }
    }

    pub fn valid_for(&self, name: &str) -> bool {
        let minimum = match name {
            toolchain::COMPILE => 68,
            toolchain::LINK => 64,
            "artifact" => 0,
            _ => return false,
        };

        self.bytes > minimum && valid_hash(&self.sha256)
    }

    pub fn archive(path: &Path) -> Result<Self> {
        let object = Self::of(path)?;
        let mut header = [0; 8];
        fs::File::open(path)?.read_exact(&mut header)?;
        ensure(&header == b"!<arch>\n" && object.valid_for(toolchain::COMPILE))?;
        Ok(object)
    }

    pub fn executable(path: &Path) -> Result<Self> {
        let image = Self::of(path)?;
        let mut header = [0; 20];
        fs::File::open(path)?.read_exact(&mut header)?;
        // ELF64, little endian, ET_EXEC or ET_DYN and EM_AARCH64.
        ensure(
            image.valid_for(toolchain::LINK)
                && header[..7] == *b"\x7fELF\x02\x01\x01"
                && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
                && u16::from_le_bytes([header[18], header[19]]) == 183,
        )?;
        Ok(image)
    }

    pub fn of(path: &Path) -> Result<Self> {
        let info = fs::symlink_metadata(path)?;
        ensure(info.is_file() && info.len() > 0)?;
        Ok(Self {
            bytes: info.len(),
            sha256: file_sha256(path)?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Step {
    pub attempt: String,
    pub program: String,
    pub staged_sha256: String,
    pub object_sha256: Option<String>,
    pub before: Reading,
    pub left: Option<Balance>,
    pub spawned: Option<i32>,
    pub released: Option<Reading>,
    pub executed_sha256: Option<String>,
    pub spawn_failed: bool,
    pub started: bool,
    pub reaped: Option<Exit>,
    pub after: Option<Reading>,
    pub product: Option<Product>,
    pub cleanup_us: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
    pub stdout_discarded: u64,
    pub stderr_discarded: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<Capture>,
}

impl Step {
    // A missing Started acknowledgment says nothing about exec. Only a
    // known pre-spawn failure can lack both the wait and the two EOFs.
    fn accounted(&self) -> bool {
        if self.spawn_failed {
            return self.spawned.is_none()
                && self.released.is_none()
                && self.executed_sha256.is_none()
                && !self.started
                && self.reaped.is_none();
        }

        self.reaped.is_some() && self.capture.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    pub attempt: String,
    pub input_sha256: Option<String>,
    pub since_us: u64,
    pub applied: Option<Applied>,
    pub steps: Vec<Step>,
    pub stop: Option<Stop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_request: Option<OutputRequest>,
    pub intervention: Option<Reading>,
    pub kill_sent: Option<bool>,
    pub final_reading: Option<Reading>,
    pub unexpected_children: Vec<(i32, Exit)>,
    pub no_children: bool,
    pub leaf_removed: bool,
    pub unmounted: bool,
    pub tree_removed: bool,
    pub receipt: Option<Receipt>,
}

impl Row {
    pub fn stage(&mut self, program: &str, sha: &str, before: Reading) -> Result<&mut Step> {
        let object_sha256 = if program == toolchain::LINK {
            let object = self.step()?.product.as_ref().ok_or(Error::Damaged)?;
            Some(object.sha256.clone())
        } else {
            None
        };

        self.steps.push(Step {
            attempt: self.attempt.clone(),
            program: program.into(),
            staged_sha256: sha.into(),
            before,
            object_sha256,
            ..Step::default()
        });
        self.step()
    }

    pub fn step(&mut self) -> Result<&mut Step> {
        self.steps.last_mut().ok_or(Error::Damaged)
    }

    pub fn last_exit(&self) -> Option<Exit> {
        self.steps.last()?.reaped
    }

    // A trip can follow a successful output stop while reaping or
    // collecting counters. Its termination request is a separate event.
    pub fn watchdog(&mut self, reason: Stop, reading: Option<Reading>, sent: bool) {
        self.stop = Some(reason);
        self.intervention = reading;
        self.kill_sent = Some(sent);
    }

    /// An exec error is different from losing the witness after release.
    /// Only a known pre-exec failure permits a partial compiler receipt.
    pub fn stopped_before_link(&self) -> bool {
        let Some(compiler) = self.steps.first() else {
            return false;
        };
        self.stop == Some(Stop::Io)
            && self.disposed()
            && compiler.program == toolchain::COMPILE
            && compiler.started
            && compiler.reaped == Some(Exit::Code(0))
            && compiler.after.is_some()
            && match &self.steps[1..] {
                [] => true,
                [linker] => {
                    linker.program == toolchain::LINK
                        && linker.spawn_failed
                        && !linker.started
                        && linker.reaped.is_none()
                        && linker.executed_sha256.is_none()
                }
                _ => false,
            }
    }

    pub fn complete(&self) -> bool {
        self.stop.is_none()
            && self.unexpected_children.is_empty()
            && self.last_exit() == Some(Exit::Code(0))
            && self.disposed()
    }

    pub fn disposed(&self) -> bool {
        self.no_children
            && self.final_reading.as_ref().is_some_and(|s| s.usage.empty())
            && self.leaf_removed
            && self.unmounted
            && self.tree_removed
    }

    // A reaped child and removed leaf cannot account for an open pipe.
    // The original trial has no separate capture field.
    pub fn captured(&self, fixture: Fixture) -> bool {
        fixture == Fixture::Trial || self.steps.iter().all(Step::accounted)
    }

    pub fn groups(&self) -> Vec<i32> {
        self.steps
            .iter()
            .filter(|s| s.started)
            .filter_map(|s| s.spawned)
            .collect()
    }

    pub fn delivery(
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

    /// Attribute late charges at an empty handoff to the following tool.
    /// Keep that part visible, and round only when making v1 diagnostics.
    pub fn charges(&self) -> impl Iterator<Item = (&Step, Option<u64>, u64)> {
        let mut previous = 0;
        self.steps.iter().map(move |step| {
            let gap = step.before.usage.cpu_us.saturating_sub(previous);
            let delta = step.after.as_ref().and_then(|after| {
                let cpu = after.usage.cpu_us;
                let charge = cpu.checked_sub(previous);
                previous = cpu;
                charge
            });
            (step, delta, gap)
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
