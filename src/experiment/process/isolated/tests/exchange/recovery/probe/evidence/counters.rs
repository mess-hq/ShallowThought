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

    fn follows(&self, earlier: &Self) -> bool {
        self.wall_us > earlier.wall_us
            && self.cpu_us >= earlier.cpu_us
            && self.memory_peak >= earlier.memory_peak
            && self.peak_tasks >= earlier.peak_tasks
    }
}

pub(super) fn pressure(
    case: Case,
    group: i32,
    fresh: &Sample,
    before: &Sample,
    after: &Sample,
    end: &Sample,
) -> Option<&'static str> {
    if !fresh.fresh() || !before.live(group) || !after.live(group) || !end.empty() {
        return Some("membership, task count or empty leaf unverified");
    }

    if !before.follows(fresh)
        || !after.follows(before)
        || !end.follows(after)
        || before.cpu_us == 0
        || after.cpu_us == before.cpu_us
        || !after.below_stop()
    {
        return Some("inconsistent counters or premature stop");
    }

    if end.cpu_us > CPU_US
        || end.wall_us > WALL_US
        || end.memory_peak > case.limit()
        || end.peak_tasks > Policy::reviewed().tasks
    {
        return Some("resource ceiling exceeded");
    }

    if before.scratch_used != SCRATCH / 2
        || after.scratch_used != SCRATCH
        || end.scratch_used != SCRATCH
        || before.memory_peak < 8 << 20
        || after.memory_peak < 16 << 20
        || before.memory_events_local != MemoryEvents::default()
        || after.memory_events_local != MemoryEvents::default()
    {
        return Some("pressure or clean baseline unverified");
    }

    if matches!(case, Case::Memory(_)) {
        let local = end.memory_events_local;

        if after.memory_peak >= LOWER
            || end.memory_peak != LOWER
            || local.max == 0
            || local.oom == 0
            || local.oom_kill != 1
            || end.cpu_us <= after.cpu_us
            || !end.below_stop()
        {
            return Some("fresh local memory intervention unverified");
        }
    } else if end.memory_events_local != MemoryEvents::default() {
        return Some("unexpected memory intervention");
    }

    None
}

pub(super) fn triggered(
    case: Case,
    group: i32,
    after: &Sample,
    stop: &Sample,
    end: &Sample,
) -> bool {
    let expected = match case {
        Case::Busy(_) => stop.cpu_us >= STOP_CPU && stop.wall_us < STOP_WALL,
        Case::Idle(_) => stop.wall_us >= STOP_WALL && stop.cpu_us < STOP_CPU,
        _ => false,
    };

    expected
        && stop.follows(after)
        && end.follows(stop)
        && stop.live(group)
        && stop.scratch_used == SCRATCH
        && stop.memory_events_local == MemoryEvents::default()
}
