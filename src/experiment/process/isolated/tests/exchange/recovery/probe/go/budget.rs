//! One origin for wall time and one cgroup CPU counter across both tools.
//! A decision never depends on rounded milliseconds or on CPU throttling.

use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reading {
    pub usage: Sample,
    pub throttled_us: u64,
    pub logical: u64,
    pub pids_denied: u64,
}

impl Reading {
    pub fn follows(&self, previous: &Self) -> bool {
        let a = &previous.usage;
        let b = &self.usage;
        a.cpu_us <= b.cpu_us
            && a.wall_us <= b.wall_us
            && a.peak_tasks <= b.peak_tasks
            && a.memory_peak <= b.memory_peak
            && previous.throttled_us <= self.throttled_us
            && previous.pids_denied <= self.pids_denied
            && a.memory_events_local.max <= b.memory_events_local.max
            && a.memory_events_local.oom <= b.memory_events_local.oom
            && a.memory_events_local.oom_kill <= b.memory_events_local.oom_kill
    }

    pub fn storage(&self) -> (u64, u64) {
        (self.logical, self.usage.scratch_used)
    }

    pub fn fresh(&self) -> bool {
        self.usage.empty()
            && self.usage.cpu_us == 0
            && self.usage.peak_tasks == 0
            && self.usage.memory_peak == 0
            && self.throttled_us == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Stop {
    Cpu,
    Wall,
    Memory,
    Scratch,
    Tasks,
    Output,
    Cancelled,
    Counters,
    Io,
    Owner,
    Persistence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Balance {
    pub cpu_us: u64,
    pub wall_us: u64,
    pub writable: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Budget {
    pub limits: Limits,
    pub wall_us: u64,
    pub tasks: u64,
}

impl Budget {
    pub fn new(policy: &Policy, index: usize, since_us: u64) -> Self {
        let limits = policy.limits(index);
        Self {
            limits,
            wall_us: (limits.wall_ms.get() * 1000).min(policy.outer_us.saturating_sub(since_us)),
            tasks: policy.tasks,
        }
    }

    pub fn balance(&self, reading: &Reading) -> Balance {
        let s = &reading.usage;
        Balance {
            cpu_us: (self.limits.cpu_ms.get() * 1000).saturating_sub(s.cpu_us),
            wall_us: self.wall_us.saturating_sub(s.wall_us),
            writable: self
                .limits
                .scratch_bytes
                .get()
                .saturating_sub(reading.logical.max(s.scratch_used)),
        }
    }

    /// Polls, release, final readings and replay use the same inequalities.
    /// Only a new write needs *remaining* space. A full file is allowed.
    pub fn check(
        &self,
        previous: Option<&Reading>,
        current: Option<&Reading>,
        gate: bool,
        cancelled: bool,
    ) -> std::result::Result<Balance, Stop> {
        if cancelled {
            return Err(Stop::Cancelled);
        }

        let reading = current.ok_or(Stop::Counters)?;
        let s = &reading.usage;
        let left = self.balance(reading);

        if previous.is_some_and(|p| !reading.follows(p)) {
            Err(Stop::Counters)
        } else if left.wall_us == 0 {
            Err(Stop::Wall)
        } else if left.cpu_us == 0 {
            Err(Stop::Cpu)
        } else if s.memory_peak > self.limits.memory_bytes.get()
            || s.memory_events_local != MemoryEvents::default()
        {
            Err(Stop::Memory)
        } else if s.peak_tasks > self.tasks
            || s.tasks > self.tasks
            || s.members.len() > 1
            || reading.pids_denied != 0
        {
            Err(Stop::Tasks)
        } else if s.scratch_used.max(reading.logical) > self.limits.scratch_bytes.get()
            || (gate && left.writable == 0)
        {
            Err(Stop::Scratch)
        } else {
            Ok(left)
        }
    }
}
