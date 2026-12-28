//! The last sample is taken after reaping. Neither a rate setting nor a
//! timely request to stop says what the workload ultimately consumed.

use serde::{Deserialize, Serialize};

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applied {
    pub memory_max: u64,
    pub swap_max: u64,
    pub pids_max: u64,
    pub cpu_max: String,
    pub tmpfs_bytes: u64,
    pub tmpfs_inodes: u64,
}

impl Applied {
    pub fn matches(&self, case: Case) -> bool {
        let policy = Policy::reviewed();
        self.memory_max == case.limit()
            && self.swap_max == 0
            && self.pids_max == policy.tasks
            && self.cpu_max == policy.cpu_max
            && self.tmpfs_bytes == SCRATCH
            && self.tmpfs_inodes == 8
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryEvents {
    pub max: u64,
    pub oom: u64,
    pub oom_kill: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub wall_us: u64,
    pub cpu_us: u64,
    pub memory_peak: u64,
    pub memory_events_local: MemoryEvents,
    pub scratch_used: u64,
    pub tasks: u64,
    pub peak_tasks: u64,
    pub populated: u64,
    pub members: Vec<i32>,
}

impl Sample {
    pub fn fresh(&self) -> bool {
        self.wall_us < STOP_WALL
            && *self
                == Self {
                    wall_us: self.wall_us,
                    ..Self::default()
                }
    }

    pub fn empty(&self) -> bool {
        self.populated == 0 && self.members.is_empty() && self.tasks == 0
    }

    pub fn live(&self, group: i32) -> bool {
        self.populated == 1
            && self.members == [group]
            && self.tasks > 0
            && self.tasks <= self.peak_tasks
    }

    pub fn below_stop(&self) -> bool {
        self.cpu_us < STOP_CPU && self.wall_us < STOP_WALL
    }

    pub fn below_memory_limit(&self, case: Case) -> bool {
        self.memory_peak < case.limit()
    }

    fn check_order(&self, earlier: &Self) -> Result<(), Problem> {
        if self.wall_us <= earlier.wall_us {
            return Err(Problem::WallOrder);
        }

        if self.cpu_us < earlier.cpu_us
            || self.memory_peak < earlier.memory_peak
            || self.peak_tasks < earlier.peak_tasks
        {
            return Err(Problem::CounterDecrease);
        }

        Ok(())
    }
}

pub(super) struct Samples<'a> {
    pub fresh: &'a Sample,
    pub before: &'a Sample,
    pub after: &'a Sample,
    pub end: &'a Sample,
}

impl Samples<'_> {
    pub fn check(&self, version: Version, case: Case, group: i32) -> Result<(), Problem> {
        let Self {
            fresh,
            before,
            after,
            end,
        } = *self;

        if !fresh.fresh() || !end.empty() {
            return Err(Problem::Leaf);
        }

        if !before.live(group) || !after.live(group) {
            return Err(Problem::Membership);
        }

        before.check_order(fresh)?;
        after.check_order(before)?;
        end.check_order(after)?;

        if before.cpu_us == 0 {
            return Err(Problem::InitialCharge);
        }

        // v2 also required a charge between these adjacent readings.
        if version == Version::V2 && after.cpu_us == before.cpu_us {
            return Err(Problem::V2AdjacentCharge);
        }

        if !before.below_stop() || !after.below_stop() {
            return Err(Problem::LiveThreshold);
        }

        if end.cpu_us > CPU_US
            || end.wall_us > WALL_US
            || end.memory_peak > case.limit()
            || end.peak_tasks > Policy::reviewed().tasks
        {
            return Err(Problem::Ceiling);
        }

        if before.scratch_used != SCRATCH / 2
            || after.scratch_used != SCRATCH
            || end.scratch_used != SCRATCH
            || before.memory_peak < 8 << 20
            || after.memory_peak < 16 << 20
            || before.memory_events_local != MemoryEvents::default()
            || after.memory_events_local != MemoryEvents::default()
        {
            return Err(Problem::Pressure);
        }

        if matches!(case, Case::Healthy | Case::Memory(_)) && !end.below_stop() {
            return Err(Problem::FinishThreshold);
        }

        // v2 required a strict After baseline only for local OOM evidence.
        let memory_case = matches!(case, Case::Memory(_));

        if (version == Version::V3 || memory_case) && !after.below_memory_limit(case) {
            return Err(match version {
                Version::V2 => Problem::LocalOom,
                Version::V3 => Problem::AfterMemory,
            });
        }

        if memory_case {
            return self.memory();
        }

        if end.memory_events_local != MemoryEvents::default() {
            return Err(Problem::UnexpectedOom);
        }

        if case == Case::Healthy && end.cpu_us <= before.cpu_us {
            return Err(Problem::CpuProgress);
        }

        Ok(())
    }

    fn memory(&self) -> Result<(), Problem> {
        let end = self.end;
        let local = end.memory_events_local;

        if end.memory_peak != LOWER || local.max == 0 || local.oom == 0 || local.oom_kill != 1 {
            return Err(Problem::LocalOom);
        }

        if end.cpu_us <= self.after.cpu_us {
            return Err(Problem::CpuProgress);
        }

        Ok(())
    }

    pub fn triggered(&self, case: Case, group: i32, stop: &Sample) -> Result<(), Problem> {
        stop.check_order(self.after)?;
        self.end.check_order(stop)?;

        if !stop.live(group)
            || stop.scratch_used != SCRATCH
            || stop.memory_events_local != MemoryEvents::default()
        {
            return Err(Problem::StopMembership);
        }

        // The live CPU crossing itself proves growth. For idle a charge
        // already visible at After suffices, but a teardown charge cannot.
        let progressed = match case {
            Case::Busy(_) if stop.wall_us < STOP_WALL => stop.cpu_us >= STOP_CPU,
            Case::Idle(_) if stop.wall_us >= STOP_WALL && stop.cpu_us < STOP_CPU => {
                stop.cpu_us > self.before.cpu_us
            }
            _ => return Err(Problem::StopThreshold),
        };

        if !progressed {
            return Err(Problem::CpuProgress);
        }

        Ok(())
    }
}
