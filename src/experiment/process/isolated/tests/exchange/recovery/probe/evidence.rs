//! Raw observations in, one conservative decision out. No stored verdict,
//! filenames, process handles or instructions to carry out on replay.

use std::fmt::Write;
use std::io;

use serde::{Deserialize, Serialize};

use super::digest;

pub(super) const FIXTURE_SHA: &str =
    "7dcabf3ed2fb7ac16d6d9039fe419474eaa8539bbfe5761cb1cc5a22bf9aa2a6";

pub(super) const FIXTURE: &str = include_str!("fixture.rs");
pub(super) const MEMORY: u64 = 64 << 20;
pub(super) const SCRATCH: u64 = 1 << 20;
pub(super) const CPU_US: u64 = 400_000;
pub(super) const WALL_US: u64 = 2_500_000;
pub(super) const STOP_CPU: u64 = 200_000;
pub(super) const STOP_WALL: u64 = 1_500_000;
pub(super) const CASES: [(Side, Load); 4] = [
    (Side::Before, Load::Busy),
    (Side::After, Load::Busy),
    (Side::Before, Load::Idle),
    (Side::After, Load::Idle),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Side {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Load {
    Busy,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub version: u32,
    pub fixture_sha256: String,
    pub memory_bytes: u64,
    pub swap_bytes: u64,
    pub tasks: u64,
    pub cpu_max: String,
    pub scratch_bytes: u64,
    pub cpu_us: u64,
    pub wall_us: u64,
    pub stop_cpu_us: u64,
    pub stop_wall_us: u64,
}

impl Policy {
    pub fn reviewed() -> Self {
        Self {
            version: 1,
            fixture_sha256: digest(FIXTURE.as_bytes()),
            memory_bytes: MEMORY,
            swap_bytes: 0,
            tasks: 4,
            cpu_max: "50000 100000".into(),
            scratch_bytes: SCRATCH,
            cpu_us: CPU_US,
            wall_us: WALL_US,
            stop_cpu_us: STOP_CPU,
            stop_wall_us: STOP_WALL,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) enum Stage {
    Fixture,
    CgroupV2,
    ReadOnlyCgroup,
    Delegation,
    Namespaces,
    InterruptedGuard,
    Subreaper,
    ScratchMount,
    Controls,
    Dispatch,
    Membership,
    Checkpoint,
    OwnerDeath,
    Survivor,
    Watchdog,
    Reaping,
    FinalCounters,
    Journal,
    Disposal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub policy: Policy,
    pub kernel: String,
    pub arch: String,
    pub cgroup_v2: bool,
    pub read_only: Option<bool>,
    pub stopped_at: Option<Stage>,
    pub rows: Vec<Row>,
}

impl Report {
    pub fn met(&self) -> bool {
        self.cgroup_v2
            && self.read_only == Some(false)
            && self.stopped_at.is_none()
            && self.rows.len() == CASES.len()
            && self.rows.iter().all(|row| row.problem().is_none())
    }

    pub fn screen(&self) -> io::Result<String> {
        let valid = |s: &str| {
            (1..=128).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        };

        if self.policy != Policy::reviewed()
            || self.policy.fixture_sha256 != FIXTURE_SHA
            || !valid(&self.kernel)
            || !valid(&self.arch)
            || (!self.rows.is_empty() && (!self.cgroup_v2 || self.read_only != Some(false)))
            || self.rows.len() > CASES.len()
            || self
                .rows
                .iter()
                .zip(CASES)
                .any(|(r, case)| (r.side, r.load) != case)
        {
            return Err(io::Error::other("unknown host, policy or case order"));
        }

        let mut out = format!("Linux {} · {} · owner loss v1\n", self.kernel, self.arch);
        writeln!(out, "Ceilings · {MEMORY} B memory · {SCRATCH} B scratch · {CPU_US} µs CPU · {WALL_US} µs wall").unwrap();

        for row in &self.rows {
            row.describe(&mut out);
        }

        if let Some(stage) = self.stopped_at {
            match stage {
                Stage::ReadOnlyCgroup if self.cgroup_v2 && self.read_only == Some(true) => out
                    .push_str("Stopped · cgroup v2 is read-only. No delegated group available.\n"),
                Stage::InterruptedGuard => out.push_str(
                    "Guard interrupted · launches and cleanup unknown. Preserve the directory.\n",
                ),
                Stage::Reaping | Stage::Disposal => {
                    out.push_str("Cleanup unconfirmed · preserve the directory.\n")
                }
                _ => writeln!(out, "Stopped at {stage:?}").unwrap(),
            }
        }

        if self.rows.is_empty()
            && matches!(
                self.stopped_at,
                Some(
                    Stage::Fixture
                        | Stage::CgroupV2
                        | Stage::ReadOnlyCgroup
                        | Stage::Delegation
                        | Stage::Namespaces
                        | Stage::Subreaper
                )
            )
        {
            out.push_str("0 workload launches · neither checkpoint exercised\n");
        }

        if self.met() {
            out.push_str("OBSERVED within bounds on this host only\n");
        } else {
            out.push_str("UNVERIFIED · do not rely on these bounds\n");
        }

        out.push_str("Saved evaluator execution remains ON HOLD.\n");
        Ok(out)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Applied {
    pub memory_max: u64,
    pub swap_max: u64,
    pub pids_max: u64,
    pub cpu_max: String,
    pub tmpfs_bytes: u64,
}

impl Applied {
    pub fn matches(&self) -> bool {
        let policy = Policy::reviewed();
        self.memory_max == policy.memory_bytes
            && self.swap_max == policy.swap_bytes
            && self.pids_max == policy.tasks
            && self.cpu_max == policy.cpu_max
            && self.tmpfs_bytes == policy.scratch_bytes
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Sample {
    pub wall_us: u64,
    pub cpu_us: u64,
    pub memory_peak: u64,
    pub scratch_used: u64,
    pub populated: u64,
    pub members: Vec<i32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observations {
    pub applied: Option<Applied>,
    pub witnessed_group: Option<i32>,
    pub before: Option<Sample>,
    pub owner_signal: Option<i32>,
    pub after: Option<Sample>,
    pub trigger: Option<Sample>,
    pub kill_sent: bool,
    pub reaped: Vec<(i32, Option<i32>)>,
    pub no_children: bool,
    pub end: Option<Sample>,
    pub journal_groups: Option<Vec<i32>>,
    pub held_without_receipt: bool,
    pub group_removed: bool,
    pub tree_removed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    pub side: Side,
    pub load: Load,
    pub data: Observations,
}

impl Row {
    fn describe(&self, out: &mut String) {
        let outcome = self.problem().unwrap_or("within bounds");
        writeln!(out, "{:?} Started · {:?} · {outcome}", self.side, self.load).unwrap();

        if let Some(s) = &self.data.end {
            writeln!(
                out,
                "  {} B peak · {} B scratch · {} µs CPU · {} µs wall · populated {}",
                s.memory_peak, s.scratch_used, s.cpu_us, s.wall_us, s.populated
            )
            .unwrap();
        }
    }

    pub fn problem(&self) -> Option<&'static str> {
        let d = &self.data;

        if !d.applied.as_ref().is_some_and(Applied::matches) {
            return Some("controls unverified");
        }

        let Some(pid) = d.witnessed_group.filter(|pid| *pid > 0) else {
            return Some("launch unverified");
        };

        let expected = match self.side {
            Side::Before => vec![],
            Side::After => vec![pid],
        };

        if d.owner_signal != Some(9)
            || d.journal_groups.as_ref() != Some(&expected)
            || !d.held_without_receipt
        {
            return Some("owner death or durable checkpoint unverified");
        }

        let (Some(before), Some(after), Some(stop), Some(end)) =
            (&d.before, &d.after, &d.trigger, &d.end)
        else {
            return Some("missing counter sample");
        };

        if [before, after, stop]
            .iter()
            .any(|s| s.populated != 1 || s.members != [pid])
        {
            return Some("live group unverified");
        }

        if !d.kill_sent
            || d.reaped != [(pid, Some(9))]
            || !d.no_children
            || end.populated != 0
            || !end.members.is_empty()
            || !d.group_removed
            || !d.tree_removed
        {
            return Some("cleanup unconfirmed");
        }

        self.pressure(before, after, stop, end)
    }

    fn pressure(
        &self,
        before: &Sample,
        after: &Sample,
        stop: &Sample,
        end: &Sample,
    ) -> Option<&'static str> {
        let samples = [before, after, stop, end];

        if samples.windows(2).any(|pair| {
            pair[0].cpu_us > pair[1].cpu_us
                || pair[0].wall_us >= pair[1].wall_us
                || pair[0].memory_peak > pair[1].memory_peak
        }) || before.wall_us == 0
            || before.cpu_us == 0
            || before.memory_peak == 0
        {
            return Some("inconsistent counters");
        }

        if end.cpu_us > CPU_US
            || end.wall_us > WALL_US
            || end.memory_peak > MEMORY
            || samples.iter().any(|s| s.scratch_used > SCRATCH)
        {
            return Some("resource ceiling exceeded");
        }

        if before.scratch_used != SCRATCH / 2
            || [after, stop, end].iter().any(|s| s.scratch_used != SCRATCH)
            || before.memory_peak < 8 << 20
            || after.memory_peak < 16 << 20
            || after.cpu_us <= before.cpu_us
        {
            return Some("post-death pressure unverified");
        }

        let triggered = match self.load {
            Load::Busy => stop.cpu_us >= STOP_CPU && stop.wall_us < STOP_WALL,
            Load::Idle => stop.wall_us >= STOP_WALL && stop.cpu_us < STOP_CPU,
        };

        if !triggered || after.cpu_us >= STOP_CPU || after.wall_us >= STOP_WALL {
            return Some("watchdog trigger unverified");
        }

        None
    }
}
