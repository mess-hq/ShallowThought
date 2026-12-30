//! Independently reconstruct each authorized input in order. A failed or
//! missing observation cannot support a later dispatch or a complete result.

use super::*;
use crate::experiment::process::{LIMIT, Status};

impl Run {
    pub(super) fn replay(&self) -> Result<Analysis> {
        let terms = &self.grant.terms;
        let mut result = Analysis {
            observations: Observations::empty(),
            poll: poll::Progress::default(),
            artifact: None,
            latest: self.admitted_us,
            failure: None,
            late: false,
            answers: None,
            records: Vec::new(),
        };

        for (i, intent) in self.attempts.iter().enumerate() {
            let action = result.action(self, i)?.ok_or(Failure::Missing)?;
            let expected = action.intent(self, i, intent.at_us);
            ensure(
                intent.id == expected.id
                    && intent.payload_sha256 == expected.payload_sha256
                    && (result.latest..terms.window_us()).contains(&intent.at_us)
                    && terms.enough(i, intent.at_us),
                "unexpected dispatch",
            )?;
            result.latest = intent.at_us;

            if let Some(progress) = &intent.progress {
                progress.check(self, intent, &action)?;
                result.latest = progress.at_us;
            }

            if let Some(loss) = &intent.loss {
                ensure(loss.at_us >= result.latest, "backdated loss")?;
                loss.check(self, intent, &action)?;
                result.latest = loss.at_us;
            }

            let Some(receipt) = &intent.receipt else {
                ensure(i + 1 == self.attempts.len(), "missing receipt")?;
                break;
            };
            ensure(receipt.at_us >= result.latest, "backdated receipt")?;
            result.latest = receipt.at_us;

            match (&action, &receipt.outcome) {
                (Action::Collect(_), Outcome::Scan(scan)) => {
                    result.scan(&terms.setup, intent, scan)?
                }
                (Action::Build | Action::Evaluate { .. }, Outcome::Guarded) => {
                    result.guarded(self, intent, &action)?;
                }
                (Action::Build | Action::Evaluate { .. }, Outcome::Unsent)
                    if intent.progress.is_none() =>
                {
                    result.failure =
                        Some("phase refused before dispatch · zero starts for this phase");
                }
                _ => return Err(Failure::Experiment("wrong receipt type")),
            }

            result.late = receipt.at_us >= terms.window_us();
        }

        Ok(result)
    }
}

impl Checkpoint {
    fn check(&self, run: &Run, intent: &Intent, action: &Action) -> Result<()> {
        let tested = run.tested();
        let pins = tested.selection.pins(tested.mode)?;
        let row = &self.row;
        ensure(
            !matches!(action, Action::Collect(_))
                && row.belongs(action.request(intent, tested), &pins),
            "foreign checkpoint",
        )?;

        ensure(
            row.observed_within(intent.at_us, self.at_us)
                && row.since_us < run.grant.terms.window_us()
                && row
                    .tree
                    .as_deref()
                    .is_some_and(|n| n.starts_with(".tho-") && !n.contains('/')),
            "inconsistent guard timing or scratch identity",
        )?;

        // A lost delivery can leave this as the only evidence of execution.
        // Complete receipts go through record_until in guarded below.
        if intent.receipt.is_none() {
            ensure(
                row.verify_progress(
                    &tested.selection.candidate,
                    &pins,
                    action.request(intent, tested),
                    run.grant.terms.setup.total_ms(),
                )
                .is_ok(),
                "inconsistent guard checkpoint",
            )?;
        }

        if let Action::Evaluate { .. } = action {
            let mut previous = run
                .attempts
                .iter()
                .take_while(|prior| prior.id != intent.id)
                .filter_map(|prior| prior.progress.as_deref())
                .peekable();
            ensure(previous.peek().is_some(), "missing build")?;
            for phase in previous {
                let prior = &phase.row;
                let last = prior.final_reading.as_ref().ok_or(Failure::Missing)?;
                ensure(
                    prior.tree != row.tree
                        && prior
                            .since_us
                            .checked_add(last.usage.wall_us)
                            .is_some_and(|end| end <= row.since_us),
                    "overlap or reused scratch",
                )?;
            }
        }

        Ok(())
    }
}

impl Loss {
    fn check(&self, run: &Run, intent: &Intent, action: &Action) -> Result<()> {
        ensure(
            intent.receipt.is_none() && self.at_us >= intent.at_us,
            "contradictory loss",
        )?;

        let valid = match (&self.cause, action) {
            (Cause::LostCollector(capture), Action::Collect(_)) => {
                capture.stdout.len() <= LIMIT
                    && capture.stderr.len() <= LIMIT
                    && matches!(capture.status, Status::Io(_))
            }
            (Cause::LostGuard, Action::Build | Action::Evaluate { .. }) => true,
            (Cause::Rejected { sha256, row }, Action::Build | Action::Evaluate { .. }) => {
                let tested = run.tested();
                let pins = tested.selection.pins(tested.mode)?;
                crate::experiment::execution::valid_hash(sha256)
                    && row.as_ref().is_none_or(|r| {
                        r.bounded(matches!(action, Action::Build), &pins)
                            && hash(r).as_ref().ok() == Some(sha256)
                    })
            }
            _ => false,
        };

        ensure(valid, "unrelated or oversized lost observation")
    }
}

impl Analysis {
    fn scan(&mut self, setup: &Plan, intent: &Intent, scan: &Collection) -> Result<()> {
        let captured = &scan.capture;
        ensure(
            (scan.measurement.is_none() || (scan.started && matches!(setup, Plan::Poll(_))))
                && captured.stdout.len() <= LIMIT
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
        let required = matches!(setup, Plan::Poll(_))
            && scan.started
            && captured.status == Status::Exit(0)
            && self.poll.ends_block();
        let end = scan
            .recheck
            .as_ref()
            .map_or(self.latest, |check| check.scan_end_us);
        ensure(
            required == scan.recheck.is_some() && (intent.at_us..=self.latest).contains(&end),
            "missing or backdated fixture check",
        )?;
        let elapsed = end - intent.at_us;

        self.failure = if !scan.started || captured.status != Status::Exit(0) {
            Some("collector failed or was stopped")
        } else if elapsed > setup.scan_ms() * 1000 {
            Some("scan time exceeded")
        } else if scan.recheck.as_ref().is_some_and(|check| !check.matched) {
            Some("fixture drift after block")
        } else {
            match setup {
                Plan::Profile(plan) => self.observations.push(
                    plan,
                    &intent.payload_sha256,
                    elapsed / 1000,
                    &captured.stdout,
                ),
                Plan::Poll(plan) => self.poll.push(plan, &intent.payload_sha256, elapsed, scan),
            }
            .err()
        };
        Ok(())
    }

    fn guarded(&mut self, run: &Run, intent: &Intent, action: &Action) -> Result<()> {
        let progress = intent.progress.as_deref().ok_or(Failure::Missing)?;
        ensure(
            progress.at_us == self.latest,
            "different guard receipt time",
        )?;
        let row = &progress.row;
        let tested = run.tested();
        let pins = tested.selection.pins(tested.mode)?;
        let bytes = row.record_until(
            &tested.selection.candidate,
            &pins,
            action.request(intent, tested),
            run.grant.terms.setup.total_ms(),
        )?;
        let record = Record::decode(&bytes).map_err(controls::Error::from)?;

        if !record.clean() {
            self.failure = Some("evaluator build or execution stopped");
        } else if matches!(action, Action::Build) {
            self.artifact = Some(record.artifact_sha256.clone().ok_or(Failure::Missing)?);
        } else if let Plan::Poll(plan) = &run.grant.terms.setup {
            match self.poll.accept(plan, &record.stdout) {
                Ok(answers) => self.answers = answers,
                Err(message) => self.failure = Some(message),
            }
        } else {
            self.answers = self.observations.corroborate_for(
                &record.stdout,
                run.grant.terms.purpose == "user-space-pairs-v1",
            );

            if self.answers.is_none() {
                self.failure = Some("evaluator output disagrees with the observations or contract");
            }
        }

        self.records.push(record);
        Ok(())
    }
}
