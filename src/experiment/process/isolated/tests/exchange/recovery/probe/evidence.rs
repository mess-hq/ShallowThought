//! Only the ordered facts cross into replay. Each entry commits to its
//! predecessor, starting with the ticket handed to the owner before launch.

mod counters;
mod decision;
mod plan;

use std::fmt::Write;
use std::io;

use serde::{Deserialize, Serialize};

use super::{Completion, Readings, digest};
pub(super) use counters::*;
pub(super) use decision::Problem;
pub(super) use plan::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Stage {
    Preflight,
    Namespaces,
    InterruptedGuard,
    AwaitingGuardExit,
    Subreaper,
    ScratchMount,
    Controls,
    Control,
    Dispatch,
    Membership,
    Checkpoint,
    OwnerDeath,
    Survivor,
    Watchdog,
    Reaping,
    FinalCounters,
    Output,
    Journal,
    Disposal,
    Evidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Exit {
    Code(i32),
    Signal(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Cause {
    Cpu,
    Wall,
    ReadFailed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum ReceiptState {
    Absent,
    Completed(Completion),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    pub attempt_id: String,
    pub groups: Vec<i32>,
    pub receipt: ReceiptState,
    pub new_work_held: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Event {
    Controls(Applied),
    Armed(Sample),
    Dispatched,
    Spawned(i32),
    Verified(i32),
    Released,
    Checkpoint {
        started: bool,
    },
    Before(Sample),
    OwnerExited(Exit),
    OwnerClosedPipe,
    After(Sample),
    Finish,
    MemoryStep,
    Stop {
        cause: Cause,
        sample: Option<Sample>,
        sent: bool,
    },
    Reaped {
        group: i32,
        exit: Exit,
    },
    NoChildren,
    Final(Sample),
    Output {
        stdout_bytes: u64,
        stderr_bytes: u64,
    },
    Reopened(Journal),
    GroupRemoved,
    TreeRemoved,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub event: Event,
    pub sha256: String,
}

impl Entry {
    fn link(previous: &str, event: &Event) -> String {
        digest(&serde_json::to_vec(&(previous, event)).unwrap())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Row {
    pub ticket: Ticket,
    pub events: Vec<Entry>,
}

impl Row {
    pub fn new(ticket: Ticket) -> Self {
        Self {
            ticket,
            events: vec![],
        }
    }

    pub fn record(&mut self, event: Event) {
        let previous = self
            .events
            .last()
            .map_or(&self.ticket.attempt_id, |e| &e.sha256);
        let sha256 = Entry::link(previous, &event);
        self.events.push(Entry { event, sha256 });
    }

    fn linked(&self, ticket: &Ticket) -> bool {
        let mut previous = &ticket.attempt_id;
        self.ticket == *ticket
            && self.events.iter().all(|entry| {
                let ok = entry.sha256 == Entry::link(previous, &entry.event);
                previous = &entry.sha256;
                ok
            })
    }

    fn describe(&self, version: Version, out: &mut String) {
        use Event::*;

        let case = self.ticket.case;
        let prefix = &self.ticket.attempt_id[..12];
        let outcome = self
            .check(version)
            .map_or_else(|reason| reason.to_string(), |()| "within bounds".into());
        writeln!(out, "{case:?} · {prefix} · {outcome}").unwrap();

        if version == Version::V3 {
            self.describe_cpu(out);
        }

        for entry in &self.events {
            match &entry.event {
                Stop { cause, sent, .. } => writeln!(out, "  Guard stop · {cause:?} · sent {sent}"),
                After(s) if matches!(case, Case::Memory(_)) => {
                    writeln!(out, "  Local baseline · {:?}", s.memory_events_local)
                }
                MemoryStep => writeln!(out, "  Released finite demand · {DEMAND} B total"),
                OwnerExited(status) => writeln!(out, "  Owner · {status:?}"),
                Final(s) => writeln!(
                    out,
                    "  {} B peak · {} B scratch · {} µs CPU · {} µs wall · {} peak tasks\n  Final local events · {:?}",
                    s.memory_peak, s.scratch_used, s.cpu_us, s.wall_us, s.peak_tasks, s.memory_events_local
                ),
                Reaped { exit, .. } => writeln!(out, "  Workload · {exit:?}"),
                Reopened(journal) => writeln!(
                    out, "  Reopen · {} groups · {} receipt(s) · new work held {}",
                    journal.groups.len(), usize::from(journal.receipt != ReceiptState::Absent),
                    journal.new_work_held
                ),
                _ => continue,
            }
            .unwrap();
        }
    }

    fn describe_cpu(&self, out: &mut String) {
        let (checkpoint, needs_stop) = match self.ticket.case {
            Case::Healthy => ("Before → Final", false),
            Case::Busy(_) => ("After → live CPU Stop", true),
            Case::Idle(_) => ("Before → live wall Stop", true),
            Case::Memory(_) => ("After → Final", false),
        };

        let (mut before, mut after, mut end) = (None, None, None);
        let mut stops = Vec::new();

        for entry in &self.events {
            match &entry.event {
                Event::Before(s) => before = Some(s.cpu_us),
                Event::After(s) => after = Some(s.cpu_us),
                Event::Stop { sample, .. } => stops.push(sample.as_ref().map(|s| s.cpu_us)),
                Event::Final(s) => end = Some(s.cpu_us),
                _ => {}
            }
        }

        let cpu =
            |value: Option<u64>| value.map_or_else(|| "missing".into(), |v| format!("{v} µs"));
        write!(out, "  CPU progress · {checkpoint}").unwrap();
        write!(out, " · Before {} · After {}", cpu(before), cpu(after)).unwrap();

        if needs_stop && stops.is_empty() {
            stops.push(None);
        }

        for stop in stops {
            write!(out, " · Stop {}", cpu(stop)).unwrap();
        }

        writeln!(out, " · Final {}", cpu(end)).unwrap();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum GuardStatus {
    Stopped(Stage),
    Exited { code: i32, sha256: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub plan: Plan,
    pub attempts: [Ticket; 7],
    pub rechecked: Option<Readings>,
    pub rows: Vec<Row>,
    pub guard: GuardStatus,
}

impl Report {
    pub fn new(plan: Plan) -> Self {
        let attempts = plan.tickets();
        Self {
            plan,
            attempts,
            rechecked: None,
            rows: vec![],
            guard: GuardStatus::Stopped(Stage::InterruptedGuard),
        }
    }

    // Only the observer can confirm exit. The last complete guard.json
    // is still provisional, even if it already contains all seven rows.
    pub fn guard_exited(&mut self, code: Option<i32>) {
        match (&self.guard, code) {
            (GuardStatus::Stopped(Stage::AwaitingGuardExit), Some(0)) => {
                self.guard = self.confirmation();
            }
            (GuardStatus::Stopped(_), Some(0)) => {}
            _ => self.guard = GuardStatus::Stopped(Stage::InterruptedGuard),
        }
    }

    pub fn validate(&self) -> io::Result<Version> {
        if !self.plan.valid()
            || self.attempts != self.plan.tickets()
            || self.rows.len() > CASES.len()
            || (matches!(self.guard, GuardStatus::Exited { .. })
                && self.guard != self.confirmation())
            || !self
                .rows
                .iter()
                .zip(&self.attempts)
                .all(|(row, ticket)| row.linked(ticket))
            || (!self.rows.is_empty()
                && (!self.plan.preflight.missing().is_empty()
                    || self.rechecked.as_ref() != Some(&self.plan.preflight)))
        {
            return Err(io::Error::other(
                "unknown policy, host or inconsistent observation",
            ));
        }

        Ok(self.plan.version)
    }

    pub fn met(&self) -> bool {
        self.plan.origin == Origin::Linux && self.complete()
    }

    pub fn complete(&self) -> bool {
        let Ok(version) = self.validate() else {
            return false;
        };
        matches!(self.guard, GuardStatus::Exited { code: 0, .. })
            && self.rows.len() == CASES.len()
            && self.rows.iter().all(|row| row.check(version).is_ok())
    }

    pub fn screen(&self) -> io::Result<String> {
        let version = self.validate()?;
        let plan = &self.plan;
        let number = u32::from(version);
        let mut out = format!(
            "Linux {} · {} · owner loss v{number}\n",
            plan.kernel, plan.arch
        );
        writeln!(
            out,
            "Observation {} · build {}",
            plan.observation_id, plan.build.revision
        )
        .unwrap();
        writeln!(out, "Policy · {MEMORY} B memory ({LOWER} B for memory cases) · {SCRATCH} B scratch · {CPU_US} µs CPU · {WALL_US} µs wall").unwrap();

        if plan.origin == Origin::Synthetic {
            out.push_str("SYNTHETIC · no host measurement\n");
        }

        for row in &self.rows {
            row.describe(version, &mut out);
        }

        self.summary(&mut out);
        out.push_str("Saved evaluator execution remains ON HOLD.\n");
        Ok(out)
    }

    fn confirmation(&self) -> GuardStatus {
        let tips: Vec<_> = self
            .rows
            .iter()
            .map(|row| (&row.ticket, row.events.last().map(|entry| &entry.sha256)))
            .collect();
        let exit = ("guard exit", 0, &self.plan.observation_id, tips);
        GuardStatus::Exited {
            code: 0,
            sha256: digest(&serde_json::to_vec(&exit).unwrap()),
        }
    }

    fn summary(&self, out: &mut String) {
        let missing = self
            .rechecked
            .as_ref()
            .unwrap_or(&self.plan.preflight)
            .missing();

        if self.rows.is_empty()
            && self.guard == GuardStatus::Stopped(Stage::Preflight)
            && !missing.is_empty()
        {
            writeln!(
                out,
                "BLOCKED · {}\n0 workload launches · 0 releases",
                missing.join(" · ")
            )
            .unwrap();
            return;
        }

        let events = self.rows.iter().flat_map(|r| &r.events);
        let launched = events
            .clone()
            .filter(|e| matches!(e.event, Event::Spawned(_)))
            .count();
        let released = events.filter(|e| e.event == Event::Released).count();
        writeln!(
            out,
            "Witnessed · {launched} workload launches · {released} releases"
        )
        .unwrap();

        if self.met() {
            out.push_str("DEMONSTRATED · healthy control and six loss cases on this host only\n");
            return;
        }

        if let GuardStatus::Stopped(stage) = self.guard {
            writeln!(out, "Stopped at {stage:?}").unwrap();
        }

        out.push_str(
            "HOLD · unverified. Counts may be incomplete. Preserve the directory. Do not retry.\n",
        );
    }
}
