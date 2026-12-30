//! The measured Linux Go boundary. Only portable evidence and its reader
//! are needed on the Mac. Workload selection belongs to the caller.

mod budget;
mod capture;
mod counters;
#[cfg(any(test, target_os = "linux"))]
mod filter;
mod observation;
mod operator;
mod phase;
pub(crate) use operator::boundary_operation;
mod policy;
mod progress;
pub(in crate::experiment) mod recipe;
#[cfg(test)]
pub(in crate::experiment) mod tests;
mod verify;
#[cfg(any(test, target_os = "linux"))]
pub(in crate::experiment) mod workspace;

pub(in crate::experiment) use policy::{Candidate, Origin, Policy, Selection, TARGET, WINDOW_MS};
#[cfg(target_os = "linux")]
pub(in crate::experiment) mod linux;
mod preflight;
pub(in crate::experiment) use preflight::Readings;

use crate::experiment::bundle::digest;
use serde::{Deserialize, Serialize};

pub(in crate::experiment) use budget::{Balance, Budget, Reading, Stop};
#[cfg(any(test, target_os = "linux"))]
pub(super) use capture::CaptureStart;
pub(in crate::experiment) use capture::{Capture, OutputRequest};
pub(in crate::experiment) use counters::{Applied, Exit, MemoryEvents, Sample};
#[cfg(any(test, target_os = "linux"))]
pub(in crate::experiment) use phase::Product;
#[cfg(test)]
pub(in crate::experiment) use phase::Receipt;
pub(in crate::experiment) use phase::{Row, Step};

pub(in crate::experiment) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub(in crate::experiment) enum Error {
    #[error("guard evidence does not match the selected boundary")]
    Damaged,
    #[cfg(target_os = "linux")]
    #[error("{0}")]
    Blocked(&'static str),
    /// No phase could have been sent. Initial setup may return this only
    /// before a guard exists. A refused later phase still owes disposal.
    #[error("phase refused before dispatch")]
    Unsent,
    #[error("runner or guard unavailable")]
    Lost,
    #[cfg(all(test, target_os = "linux"))]
    #[error("interrupted progress write")]
    Interrupted,
    #[error("unconfirmed guard cleanup")]
    Held,
    #[error("runner I/O failed")]
    Io(#[from] std::io::Error),
    #[error("invalid runner message")]
    Data(#[from] serde_json::Error),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::experiment) enum Trace {
    Legacy,
    Bounded,
}

fn ensure(condition: bool) -> Result<()> {
    condition.then_some(()).ok_or(Error::Damaged)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Closed {
    pub claim: String,
    pub guard: i32,
    pub exit: Exit,
    pub disposed: bool,
}

impl Closed {
    pub fn confirmed(&self, claim: &str) -> bool {
        self.claim == claim && self.guard > 0 && self.exit == Exit::Code(0) && self.disposed
    }
}

pub(in crate::experiment) trait Runner {
    fn dispatch(
        &mut self,
        request: crate::experiment::controls::Request<'_>,
        payload: &str,
        checkpoint: &mut dyn FnMut(&Row) -> Result<()>,
    ) -> Result<Row>;

    fn finish(&mut self) -> Result<Closed>;
}

#[cfg(target_os = "linux")]
pub(in crate::experiment) use linux::{reviewed, runner};

#[cfg(not(target_os = "linux"))]
pub(in crate::experiment) fn reviewed(
    _: &std::path::Path,
) -> std::result::Result<Selection, &'static str> {
    Err(UNSUPPORTED)
}

pub(in crate::experiment) const UNSUPPORTED: &str = "Unsupported target. Use the reviewed Linux ARM64 installation with its private THO_HOME. This host can inspect copied evidence offline";

#[cfg(not(target_os = "linux"))]
pub(in crate::experiment) fn runner(
    _: &std::path::Path,
    _: &str,
    _: &Selection,
    _: Origin,
    _: u64,
    _: &std::sync::atomic::AtomicBool,
) -> Result<Box<dyn Runner>> {
    Err(Error::Lost)
}

pub(in crate::experiment) fn tick_us() -> u64 {
    use rustix::time::{ClockId, clock_gettime};
    #[cfg(target_os = "linux")]
    let clock = ClockId::Boottime;
    #[cfg(not(target_os = "linux"))]
    let clock = ClockId::Monotonic;
    let now = clock_gettime(clock);
    std::time::Duration::new(now.tv_sec as u64, now.tv_nsec as u32).as_micros() as u64
}
