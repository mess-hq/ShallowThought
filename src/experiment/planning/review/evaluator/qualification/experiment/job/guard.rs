//! One build and one trial. Only the live guard has the sealed binary.
//! Its last observation and its subsequent disposal are different facts.

use super::*;

impl Job {
    pub(super) fn evaluate(
        &self,
        runner: &mut dyn go::Runner,
        intent: &Intent,
        action: &Action,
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
        let result = runner.dispatch(request, payload, &mut |row| {
            self.progress(intent, request, row, None)
                .map_err(|_| go::Error::Held)
        });

        match result {
            Ok(row) => self.progress(intent, request, &row, Some(self.signals.now())),
            Err(error) => {
                self.interrupt(Stop::LostGuard)?;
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
                current.receipt = finished.map(|at_ms| Receipt { at_ms, scan: None });

                // Final acceptance includes cross-phase checks such as
                // non-overlap and fresh scratch, just like cold replay.
                if finished.is_none() || run.latest().is_ok() {
                    return Ok(true);
                }

                let last = run.attempts.last_mut().ok_or(Failure::Missing)?;
                last.progress = prior;
                last.receipt = None;
            }

            run.stop.get_or_insert(Stop::Rejected {
                sha256: hash(row)?,
                row: row
                    .bounded(request.input_sha256.is_none(), &pins)
                    .then(|| Box::new(row.clone())),
            });
            Ok(false)
        })?;
        ensure(accepted, "foreign or regressed guard observation")
    }

    pub(super) fn close(&self, result: go::Result<go::Closed>) -> Result<()> {
        match result {
            Ok(closed) if closed.confirmed(&self.terms.id) => self.update(|run| {
                ensure(run.guarded() && run.closed.is_none(), "unexpected disposal")?;
                run.closed = Some(closed);
                Ok(())
            }),
            _ => {
                self.interrupt(Stop::LostDisposal)?;
                Err(Failure::Missing)
            }
        }
    }
}
