//! What a runner knows beside a record: the boundary a program ran in, the
//! limits as applied and the reason for each refusal. The v1 schema stays
//! fixed, so none of this enters it. No field holds a private path.

use serde::{Deserialize, Serialize};

use super::{Cleanup, Limits, Phase, Record, Status};

/// One control and the component that holds the workload to it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Control {
    pub name: String,
    pub enforced_by: String,
}

/// A host program the boundary depends on, identified by its bytes.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Component {
    pub name: String,
    pub sha256: String,
}

/// What a host has just shown it can hold a phase to. Only a successful
/// preflight returns one.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Boundary {
    pub controls: Vec<Control>,
    /// The operating system build that enforces the policy. Its meaning can
    /// change with an update while the policy text stays the same.
    pub system: Option<String>,
    pub components: Vec<Component>,
}

/// One launch. A clean build has two and a clean run has one.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Launch {
    pub program: String,
    /// Its process group, for whoever has to look for survivors.
    pub group: i32,
    /// Whether the program itself ran, as opposed to the launcher before it.
    pub reached: Option<bool>,
    pub end: String,
    pub cleanup_ms: u64,
    /// Both describe the launcher if the program was not reached.
    pub cpu_ms: Option<u64>,
    pub peak_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Diagnostics {
    /// Why nothing ran, what failed on the host's side or why cleanup is
    /// unknown. `launches` tells which programs ran regardless.
    pub reason: Option<String>,
    /// Absent when no program was reached, because then nothing was held.
    pub boundary: Option<Boundary>,
    /// The request narrowed by the shared deadline, the stream cap and the
    /// granularity of the memory control. Absent like the boundary.
    pub effective: Option<Limits>,
    /// Includes a launcher that stopped before its program.
    pub launches: Vec<Launch>,
    pub scratch_bytes: Option<u64>,
    /// Disk blocks behind those bytes, in case a program reserved more.
    pub scratch_allocated: Option<u64>,
    /// What an unknown cleanup left in place: the runner's private directory
    /// and the one inside it, both by name.
    pub retained: Option<String>,
}

impl Diagnostics {
    /// Whether both can be about the same attempt. A record that passes on
    /// its own is still worth no more than the account that comes with it.
    ///
    /// These are the rules of `tho-isolated-1`, and evidence saved from it has
    /// to keep passing them. Choose by `record.runner` before adding others.
    pub fn agree(&self, record: &Record) -> bool {
        let launched = launched(&self.launches);
        let last = self.launches.last();

        // The compiler and the linker, or the evaluator alone.
        let steps = match record.phase {
            Phase::Build => 2,
            Phase::Run => 1,
        };

        let counted = if record.clean() {
            self.launches.len() == steps
        } else {
            self.launches.len() <= steps
        };

        // The linker follows only a compiler that was reached.
        let earlier = self.launches.split_last().map_or(&[][..], |(_, rest)| rest);
        let ordered = earlier.iter().all(|launch| launch.reached == Some(true));

        // Only a program can end in one of these ways, never its launcher.
        // One stopped at a limit may be gone before anybody identified it.
        let ended = match record.status {
            Status::Exit | Status::Signal => {
                self.reason.is_none() && last.is_some_and(|l| l.reached == Some(true))
            }
            Status::ResourceLimit | Status::OutputLimit => {
                self.reason.is_none() && last.is_some_and(|l| l.reached != Some(false))
            }
            _ => true,
        };

        let started = match record.cleanup {
            Cleanup::NotStarted => !launched,
            Cleanup::Confirmed => last.is_some(),
            Cleanup::Unknown => true,
        };

        let explained = self.reason.is_some()
            || (record.cleanup == Cleanup::Confirmed && record.status != Status::IoError);

        let held = self.boundary.is_some() == launched
            && self.effective.is_some() == launched
            && self.effective.is_none_or(|e| e.within(&record.limits));

        let measured = peak(&self.launches) == record.peak_bytes;
        let kept = self.retained.is_none() || record.cleanup == Cleanup::Unknown;
        counted && ordered && ended && started && explained && held && measured && kept
    }
}

/// The most memory any program of a phase held. One unmeasured program leaves
/// it unknown, and a launcher does not count.
pub(in crate::experiment) fn peak(launches: &[Launch]) -> Option<u64> {
    launches
        .iter()
        .filter(|launch| launch.reached != Some(false))
        .map(|launch| launch.peak_bytes)
        .reduce(|a, b| Some(a?.max(b?)))
        .flatten()
}

/// Whether any program of a phase may have run. A launcher that never reached
/// its program is no launch at all.
pub(in crate::experiment) fn launched(launches: &[Launch]) -> bool {
    launches.iter().any(|launch| launch.reached != Some(false))
}
