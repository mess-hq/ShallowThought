//! One build and one trial. Only the live guard has the sealed binary.
//! Its last observation and its subsequent disposal are different facts.

use super::*;

impl Job {
    pub(super) fn evaluate(
        &self,
        runner: &mut dyn go::Runner,
        intent: &Intent,
        action: &Action,
        guarded: &mut bool,
    ) -> Result<()> {
        let tested = &self.terms.tested;
        let request = action.request(intent, tested);

        let payload = match action {
            Action::Build => &self.source,
            Action::Evaluate { input, .. } => input,
            Action::Collect(_) => return Err(Failure::Missing),
        };

        ensure(
            digest(payload.as_bytes()) == intent.payload_sha256,
            "changed phase input",
        )?;
        let mut witnessed = false;

        let result = if self.signals.cancelled.load(Ordering::Acquire)
            || self.now() >= self.terms.window_us()
        {
            Err(go::Error::Unsent)
        } else {
            runner.dispatch(request, payload, &mut |row| {
                witnessed = true;
                self.progress(intent, request, row, None)
                    .map_err(|_| go::Error::Held)
            })
        };

        let at_us = self.now();

        if matches!(result, Err(go::Error::Unsent)) && !witnessed {
            // The build has no guard to wait for. A refused trial still
            // owes the owner disposal of the preceding build's artifact.
            return self.update(|run| {
                pending(run, intent)?.receipt = Some(Receipt {
                    at_us,
                    outcome: Outcome::Unsent,
                });
                Ok(())
            });
        }

        *guarded = true;

        match result {
            Ok(row) => self.progress(intent, request, &row, Some(at_us)),
            Err(error) => {
                self.loss(intent, Cause::LostGuard, at_us)?;
                Err(error.into())
            }
        }
    }

    fn progress(
        &self,
        intent: &Intent,
        request: controls::Request<'_>,
        row: &go::Row,
        finished: Option<u64>,
    ) -> Result<()> {
        let tested = &self.terms.tested;
        let pins = tested.selection.pins(tested.mode)?;
        let accepted = self.update(|run| {
            let current = pending(run, intent)?;

            if row.belongs(request, &pins)
                && current.progress.as_ref().is_none_or(|old| row.extends(old))
            {
                let prior = current.progress.replace(Box::new(row.clone()));
                current.receipt = finished.map(|at_us| Receipt {
                    at_us,
                    outcome: Outcome::Guarded,
                });

                // Final acceptance includes cross-phase checks such as
                // non-overlap and fresh scratch, just like cold replay.
                if finished.is_none() || run.latest().is_ok() {
                    return Ok(true);
                }

                let last = run.attempts.last_mut().ok_or(Failure::Missing)?;
                last.progress = prior;
                last.receipt = None;
            }

            let cause = Cause::Rejected {
                sha256: hash(row)?,
                row: row
                    .bounded(request.input_sha256.is_none(), &pins)
                    .then(|| Box::new(row.clone())),
            };
            pending(run, intent)?.loss = Some(Loss {
                at_us: finished.unwrap_or_else(|| self.now()),
                cause,
            });
            Ok(false)
        })?;
        ensure(accepted, "foreign or regressed guard observation")
    }

    pub(super) fn close(&self, result: go::Result<go::Closed>) -> Result<()> {
        let closed = result.ok();
        let confirmed = closed.as_ref().is_some_and(|c| c.confirmed(&self.terms.id));

        self.update(|run| {
            ensure(
                run.guarded() && run.disposal.is_none(),
                "unexpected disposal",
            )?;
            run.disposal = Some(match closed {
                Some(witness) if confirmed => Disposal::Confirmed(witness),
                other => Disposal::Lost(other),
            });
            Ok(())
        })?;
        ensure(confirmed, "unconfirmed guard disposal")
    }
}
