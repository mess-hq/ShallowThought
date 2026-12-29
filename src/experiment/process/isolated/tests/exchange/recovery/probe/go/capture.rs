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

pub(super) fn drain(
    row: &mut Row,
    fixture: Fixture,
    streams: &mut Streams,
    mark: (usize, usize),
    grace: Duration,
) -> Result<()> {
    let early = streams.truncated();
    streams.close(grace)?;
    let step = row.step()?;
    step.stdout = streams.stdout.bytes[mark.0..].to_vec();
    step.stderr = streams.stderr.bytes[mark.1..].to_vec();
    step.truncated = streams.truncated();
    step.stdout_discarded = streams.stdout.discarded;
    step.stderr_discarded = streams.stderr.discarded;

    if fixture == Fixture::Output {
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
