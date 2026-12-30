//! The owner and guard sample the same preview origin independently.
//! Keep these bounds with the intent even if delivery is interrupted.

use super::super::Failure;
use super::{Cleanup, Deserialize, End, Result, Serialize, State, go, require};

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

    pub(super) fn check_times(&self, reserved: &[(i64, String)]) -> Result<()> {
        let deadline = self.consent.terms.budget.deadline_ms;
        let mut last = self.admitted_ms;
        let mut uncertain = false;
        require(last < deadline, "late admission")?;

        for (i, intent) in self.intents.iter().enumerate() {
            require(
                !uncertain
                    && intent.attempt == reserved[i].1
                    && intent.at_ms >= last
                    && intent.at_ms < deadline,
                "invalid intent",
            )?;

            if let Some(receipt) = &intent.receipt {
                if receipt.late {
                    require(
                        i + 1 == self.intents.len()
                            && matches!(
                                self.end,
                                Some(End::Uncertain | End::Cancelled | End::Expired | End::Retired)
                            ),
                        "continued after retirement",
                    )?;
                } else {
                    require(receipt.at_ms < deadline, "late settlement")?;
                }

                last = receipt.at_ms;
                uncertain = receipt.verify(intent.at_ms)? == Cleanup::Unknown;
            } else {
                require(i + 1 == self.intents.len(), "gap in observations")?;
                last = intent.at_ms;
            }
        }

        self.check_end(last, uncertain)
    }
}
