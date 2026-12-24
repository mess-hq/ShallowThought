//! What a reviewer needs beside a record: the boundary a program ran in, the
//! limits as applied and the reason for each refusal. The v1 schema stays
//! fixed, so none of this enters it. No field holds a private path.

use std::io;

use serde::Serialize;

use crate::experiment::execution::Limits;

/// One control and the component that holds the workload to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Control {
    pub name: &'static str,
    pub enforced_by: String,
}

/// A host program the boundary depends on, identified by its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Component {
    pub name: &'static str,
    pub sha256: String,
}

/// What a host has just shown it can hold a phase to. Only a successful
/// preflight returns one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Boundary {
    pub controls: Vec<Control>,
    /// The operating system build that enforces the policy. Its meaning can
    /// change with an update while the policy text stays the same.
    pub system: Option<String>,
    pub components: Vec<Component>,
}

/// One launch. A build has two and a run has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Launch {
    pub program: &'static str,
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Evidence {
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

/// The cause of an I/O error without the path some libraries wrap around it.
pub(super) fn describe(error: &io::Error) -> String {
    match (error.raw_os_error(), error.kind()) {
        (Some(code), _) => io::Error::from_raw_os_error(code).to_string(),
        // Written in this module or by the standard library, without paths.
        (None, io::ErrorKind::Other) => error.to_string(),
        (None, kind) => kind.to_string(),
    }
}
