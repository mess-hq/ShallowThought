//! Portable readings for the guard and independent readers.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Exit {
    Code(i32),
    Signal(i32),
}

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
    pub fn empty(&self) -> bool {
        self.populated == 0 && self.members.is_empty() && self.tasks == 0
    }

    pub fn live(&self, group: i32) -> bool {
        self.populated == 1
            && self.members == [group]
            && self.tasks > 0
            && self.tasks <= self.peak_tasks
    }
}
