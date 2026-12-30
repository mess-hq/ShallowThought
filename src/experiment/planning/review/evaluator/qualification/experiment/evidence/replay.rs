//! Independently reconstruct each authorized input in order. A failed or
//! missing observation cannot support a later dispatch or a complete result.

use super::*;
use crate::experiment::process::{LIMIT, Status};

impl Run {
    pub(super) fn replay(&self) -> Result<Analysis> {
        let terms = &self.grant.terms;
        let mut result = Analysis {
            observations: Observations::empty(),
            artifact: None,
            latest: self.admitted_ms,
            failure: None,
            answers: None,
            records: Vec::new(),
        };

        for (i, intent) in self.attempts.iter().enumerate() {
            let action = result.action(self, i)?.ok_or(Failure::Missing)?;
            let expected = action.intent(self, i, intent.at_ms);
            ensure(
                intent.id == expected.id
                    && intent.payload_sha256 == expected.payload_sha256
                    && (result.latest..terms.until()).contains(&intent.at_ms),
                "unexpected dispatch",
            )?;
            result.latest = intent.at_ms;

            if let Some(row) = intent.progress.as_deref() {
                let tested = self.tested();
                let pins = tested.selection.pins(tested.mode)?;
                ensure(
                    !matches!(action, Action::Collect(_))
                        && row.belongs(action.request(intent, tested), &pins),
                    "foreign checkpoint",
                )?;
            }

            let Some(receipt) = &intent.receipt else {
                ensure(i + 1 == self.attempts.len(), "missing receipt")?;
                break;
            };
            ensure(receipt.at_ms >= intent.at_ms, "backdated receipt")?;
            result.latest = receipt.at_ms;

            match (&action, &receipt.scan) {
                (Action::Collect(_), Some(scan)) => result.scan(&terms.setup, intent, scan)?,
                (Action::Build | Action::Evaluate { .. }, None) => {
                    result.guarded(self, intent, &action)?;
                }
                _ => return Err(Failure::Experiment("wrong receipt type")),
            }

            if receipt.at_ms >= terms.until() {
                result.failure = Some("late receipt");
            }
        }

        Ok(result)
    }
}

impl Analysis {
    fn scan(&mut self, setup: &Setup, intent: &Intent, scan: &Collection) -> Result<()> {
        let captured = &scan.capture;
        ensure(
            captured.stdout.len() <= LIMIT
                && captured.stderr.len() <= LIMIT
                && (scan.started
                    || (captured.stdout.is_empty()
                        && captured.stderr.is_empty()
                        && matches!(
                            captured.status,
                            Status::Io(_) | Status::Cancelled | Status::Timeout
                        ))),
            "invalid collector receipt",
        )?;
        self.failure = if !scan.started || captured.status != Status::Exit(0) {
            Some("collector failed or was stopped")
        } else if self.latest - intent.at_ms > setup.scan_ms {
            Some("scan time exceeded")
        } else {
            self.observations
                .push(
                    setup,
                    &intent.payload_sha256,
                    self.latest - intent.at_ms,
                    &captured.stdout,
                )
                .err()
        };
        Ok(())
    }

    fn guarded(&mut self, run: &Run, intent: &Intent, action: &Action) -> Result<()> {
        let row = intent.progress.as_deref().ok_or(Failure::Missing)?;
        let tested = run.tested();
        let pins = tested.selection.pins(tested.mode)?;
        let bytes = row.record_until(
            &tested.selection.candidate,
            &pins,
            action.request(intent, tested),
            run.grant.terms.setup.total_ms,
        )?;
        let record = Record::decode(&bytes).map_err(controls::Error::from)?;
        ensure(
            record.elapsed_ms <= self.latest - intent.at_ms
                && row.since_us / 1000 >= intent.at_ms - run.grant.terms.issued_ms
                && row
                    .tree
                    .as_deref()
                    .is_some_and(|n| n.starts_with(".tho-") && !n.contains('/')),
            "inconsistent guard timing or scratch identity",
        )?;

        if let Action::Evaluate { .. } = action {
            let build = run
                .attempts
                .get(4)
                .and_then(|a| a.progress.as_ref())
                .ok_or(Failure::Missing)?;
            let last = build.final_reading.as_ref().ok_or(Failure::Missing)?;
            ensure(
                build.tree != row.tree
                    && build
                        .since_us
                        .checked_add(last.usage.wall_us)
                        .is_some_and(|end| end <= row.since_us),
                "overlap or reused scratch",
            )?;
        }

        if !record.clean() {
            self.failure = Some("evaluator build or execution stopped");
        } else if matches!(action, Action::Build) {
            self.artifact = Some(record.artifact_sha256.clone().ok_or(Failure::Missing)?);
        } else {
            self.answers = self.observations.corroborate(&record.stdout);

            if self.answers.is_none() {
                self.failure = Some("evaluator output disagrees with the observations or contract");
            }
        }

        self.records.push(record);
        Ok(())
    }
}
