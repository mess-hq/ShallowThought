//! The owner and guard sample the same preview origin independently.
//! Keep these bounds with the intent even if delivery is interrupted.

use super::super::Failure;
use super::{Deserialize, Result, Serialize, State, go, require};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super::super) struct Interval {
    pub start_us: u64,
    pub checkpoint_us: Option<u64>,
    pub receipt_us: Option<u64>,
}

impl Interval {
    pub fn new(start_us: u64) -> Self {
        Self {
            start_us,
            checkpoint_us: None,
            receipt_us: None,
        }
    }

    pub fn accepts(&self, row: &go::Row, at_us: u64) -> bool {
        self.checkpoint_us.is_none_or(|old| old <= at_us)
            && row.observed_within(self.start_us, at_us)
    }
}

impl State {
    pub(super) fn check_intervals(&self) -> Result<()> {
        let terms = &self.consent.terms;

        if !terms.timed() {
            return require(
                self.intents.iter().all(|i| i.interval.is_none()),
                "unexpected guard timing",
            );
        }

        let origin = terms
            .boundary
            .as_ref()
            .ok_or(Failure::Refused("missing grant origin"))?
            .issued_ms;
        let epoch = |us: u64| origin.checked_add(us / 1000);
        let mut previous = self.admitted_ms.saturating_sub(origin).saturating_mul(1000);

        for intent in &self.intents {
            let interval = intent
                .interval
                .as_ref()
                .ok_or(Failure::Refused("missing dispatch timing"))?;
            require(
                previous <= interval.start_us && epoch(interval.start_us) == Some(intent.at_ms),
                "inconsistent dispatch time",
            )?;

            match (&intent.progress, interval.checkpoint_us) {
                (None, None) => {}
                (Some(row), Some(at)) if interval.accepts(row, at) => {}
                _ => return Err(Failure::Refused("inconsistent guard timing")),
            }

            match (&intent.receipt, interval.receipt_us) {
                (None, None) => {}
                (Some(receipt), Some(at)) => {
                    require(
                        interval
                            .checkpoint_us
                            .is_some_and(|progress| progress <= at)
                            && epoch(at) == Some(receipt.at_ms),
                        "inconsistent guard receipt time",
                    )?;
                    previous = at;
                }
                _ => return Err(Failure::Refused("missing receipt timing")),
            }
        }

        Ok(())
    }
}
