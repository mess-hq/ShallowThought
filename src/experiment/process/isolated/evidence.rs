//! What a reviewer needs beside a record: the controls in force, the limits
//! as applied and the reason for each refusal. The v1 schema stays fixed, so
//! none of this enters it. No field holds a private path.

use std::io;

use serde::Serialize;

use super::record::Limits;

/// One control and the component that holds the workload to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Control {
    pub name: &'static str,
    pub enforced_by: &'static str,
}

/// A host program the boundary depends on, identified by its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Component {
    pub name: &'static str,
    pub sha256: String,
}

/// One launch. A build has two and a run has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Launch {
    pub program: &'static str,
    /// Whether the program itself ran, as opposed to the launcher before it.
    pub reached: Option<bool>,
    pub end: String,
    pub cleanup_ms: u64,
    pub cpu_ms: Option<u64>,
    pub peak_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(super) struct Evidence {
    pub refusal: Option<String>,
    pub controls: Vec<Control>,
    pub components: Vec<Component>,
    /// The request narrowed by the shared deadline, the stream cap and the
    /// granularity of the memory control. Absent when nothing was launched.
    pub effective: Option<Limits>,
    pub launches: Vec<Launch>,
    pub scratch_bytes: Option<u64>,
    /// Private files were left in place because cleanup is unknown.
    pub retained: bool,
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
