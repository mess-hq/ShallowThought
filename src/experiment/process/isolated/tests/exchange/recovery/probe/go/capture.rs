//! Both the pipe double and the gated Linux child finish here. Only EOF
//! on both descriptors can turn a prefix into an accounted capture.

use std::time::Duration;

use super::*;
use crate::experiment::process::isolated::streams::Streams;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Capture {
    Complete,
    BeforeReap,
    FinalDrain,
}

/// The request made for output is independent of any later watchdog trip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OutputRequest {
    pub at: Reading,
    pub sent: bool,
}

/// Snapshot after attachment and before the first pump. Once a descriptor
/// reaches EOF it looks the same as a reader that was never installed.
pub(super) struct CaptureStart {
    mark: (usize, usize),
    paired: bool,
}

impl CaptureStart {
    pub fn new(streams: &Streams) -> Self {
        Self {
            mark: streams.mark(),
            paired: streams.both_attached(),
        }
    }

    pub fn drain(
        self,
        row: &mut Row,
        fixture: Fixture,
        streams: &mut Streams,
        grace: Duration,
    ) -> Result<()> {
        let early = streams.truncated();
        let closed = streams.close(grace);

        if fixture == Fixture::Trial && closed.is_err() {
            return closed.map_err(Into::into);
        }

        // A held pipe can still have delivered a bounded prefix and an
        // observed excess. Preserve both without certifying EOF on error.
        let step = row.step()?;
        step.stdout = streams.stdout.bytes[self.mark.0..].to_vec();
        step.stderr = streams.stderr.bytes[self.mark.1..].to_vec();
        step.truncated = streams.truncated();
        step.stdout_discarded = streams.stdout.discarded;
        step.stderr_discarded = streams.stderr.discarded;
        closed?;

        if fixture == Fixture::Output {
            ensure(self.paired)?;
            step.capture = Some(if early {
                Capture::BeforeReap
            } else if step.truncated {
                Capture::FinalDrain
            } else {
                Capture::Complete
            });

            if step.truncated {
                row.stop.get_or_insert(Stop::Output);
            }
        }

        Ok(())
    }
}
