//! The service owns admission, the collector process groups, the isolated
//! runner and the last wait. Each new effect has its own committed intent.

mod guard;

use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use super::*;
use crate::experiment::{
    process::{Capture, Local, Status},
    service::HomeLock,
};
use collector::{Collect, Collector, Scan};
use evidence::{Action, Cause, Collection, Disposal, Intent, Loss, Outcome, Receipt, Stop};
use journal::Entry;
use preview::Terms;

pub(in crate::experiment::planning) struct Job {
    pub draft: String,
    lock: Arc<HomeLock>,
    owner: String,
    terms: Terms,
    source: String,
    signals: Signals,
    installation: super::super::Installation,
}

impl Job {
    pub fn admit(
        lock: &Arc<HomeLock>,
        confirmed: Confirmation,
        owner: &str,
    ) -> std::result::Result<Self, Error> {
        if confirmed.terms.tested.mode != Mode::Isolated {
            return Err(invalid("only an isolated qualification is eligible"));
        }

        let setup = Collector::open(lock.dir()).map_err(refused)?.setup;
        Self::claim(
            lock,
            confirmed,
            owner,
            setup,
            Signals::system().map_err(refused)?,
            go::reviewed,
        )
        .map_err(refused)
    }

    pub(in super::super::super) fn claim(
        lock: &Arc<HomeLock>,
        confirmed: Confirmation,
        owner: &str,
        setup: Setup,
        signals: Signals,
        installation: super::super::Installation,
    ) -> Result<Self> {
        confirmed.verify()?;
        let offered = &confirmed.terms;
        let selection = installation(lock.dir()).map_err(Failure::Experiment)?;
        let mut db = planning::open(lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        slot_free(&tx)?;
        let history = History::read(&tx)?;
        let review = events::load(&tx, &offered.tested.basis.source.proposal)?;
        let terms = Terms::derive(
            &tx,
            &history,
            &review,
            setup,
            offered.id.clone(),
            offered.origin(),
        )?;
        ensure(
            terms == *offered && selection == terms.tested.selection,
            "stale experiment preview",
        )?;
        let source = terms.tested.source(&review)?;
        let now = terms.elapsed_us(signals.now()).ok_or(Failure::Missing)?;
        ensure(
            lock.current() && now < terms.window_us() && !signals.cancelled.load(Ordering::Acquire),
            "cancelled or expired",
        )?;
        let run = Run {
            grant: confirmed,
            owner: owner.into(),
            admitted_us: now,
            attempts: Vec::new(),
            disposal: None,
            stop: None,
            settled_us: None,
        };
        run.verify(&history.tip(), &history.approval(&terms.tested))?;
        history.append(&tx, Entry::Experiment(Box::new(run)))?;
        tx.commit()?;
        Ok(Self {
            draft: review.draft().into(),
            lock: Arc::clone(lock),
            owner: owner.into(),
            terms,
            signals,
            source,
            installation,
        })
    }

    /// The owner and guard charge the larger of wall and boot time from
    /// preview. A missing or regressed clock closes every dispatch gate.
    fn now(&self) -> u64 {
        self.terms
            .elapsed_us(self.signals.now())
            .unwrap_or(u64::MAX)
    }

    #[cfg(test)]
    pub(in super::super::super) fn clock(&self) -> &std::sync::atomic::AtomicU64 {
        &self.signals.ms
    }

    #[cfg(test)]
    pub(in super::super::super) fn drop_after_scan_intent(self) {
        assert!(matches!(
            self.reserve().unwrap(),
            Some((Action::Collect(_), _))
        ));
    }

    pub fn run(&self) -> std::result::Result<(), Error> {
        self.start().map_err(refused)
    }

    fn start(&self) -> Result<()> {
        let terms = &self.terms;
        let Ok(collector) = Collector::open(self.lock.dir()) else {
            return self.before_start(Stop::CollectorUnavailable);
        };

        if collector.setup != terms.setup {
            return self.before_start(Stop::CollectorUnavailable);
        }

        ensure(
            terms.tested.mode == Mode::Isolated,
            "simulation cannot launch",
        )?;
        let Ok(mut runner) = go::runner(
            self.lock.dir(),
            &terms.id,
            &terms.tested.selection,
            terms.origin(),
            terms.setup.total_ms,
            &self.signals.cancelled,
        ) else {
            return self.before_start(Stop::InstallationChanged);
        };
        self.execute(&collector, runner.as_mut())
    }

    /// A failed local check after admission spends the grant but has no
    /// external effect. Record its actual cause before yielding the slot.
    fn before_start(&self, reason: Stop) -> Result<()> {
        self.update(|run| {
            ensure(run.attempts.is_empty(), "a dispatch may have started")?;
            run.stop.get_or_insert(reason);
            run.settled_us = Some(self.now());
            Ok(())
        })
    }

    pub fn cancel(&self) -> std::result::Result<(), Error> {
        self.signals.cancelled.store(true, Ordering::Release);
        self.interrupt(Stop::Cancelled).map_err(refused)
    }

    /// Revocation while a process group is running also closes its live gate.
    pub fn watch(&self) {
        let live = || -> Result<bool> {
            let mut db = planning::open(self.lock.dir())?;
            let tx = db.transaction()?;
            let tested = &self.terms.tested;
            let review = events::load(&tx, &tested.basis.source.proposal)?;
            Ok(tested.basis.loss(&review).is_none()
                && review.applicability(None).assigned()?.id == tested.assignment)
        };

        if !self.lock.current()
            || self.now() >= self.terms.window_us()
            || !matches!(live(), Ok(true))
        {
            self.signals.cancelled.store(true, Ordering::Release);
        }
    }

    /// Check the lock, claim and original decision again in every write
    /// transaction. Even a retired grant still owes the journal its receipts.
    fn update<T>(&self, change: impl FnOnce(&mut Run) -> Result<T>) -> Result<T> {
        let mut db = planning::open(self.lock.dir())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut history = History::read(&tx)?;
        let current = history.current(&self.terms.tested);
        let value = history.update(&tx, |run| {
            ensure(
                self.lock.current() && run.owner == self.owner && run.grant.terms == self.terms,
                "different owner or claim",
            )?;

            let stop = if !current {
                Some(Stop::Retired)
            } else if self.now() >= self.terms.window_us() {
                Some(Stop::Expired)
            } else if self.signals.cancelled.load(Ordering::Acquire) {
                Some(Stop::Cancelled)
            } else {
                None
            };

            if run.stop.is_none() {
                run.stop = stop;
            }

            if run.stop.is_some() {
                self.signals.cancelled.store(true, Ordering::Release);
            }

            change(run)
        })?;
        tx.commit()?;
        Ok(value)
    }

    fn interrupt(&self, reason: Stop) -> Result<()> {
        self.update(|run| {
            run.stop.get_or_insert(reason);
            Ok(())
        })
    }

    fn reserve(&self) -> Result<Option<(Action, Intent)>> {
        if !(self.installation)(self.lock.dir()).is_ok_and(|s| s == self.terms.tested.selection) {
            self.interrupt(Stop::InstallationChanged)?;
            return Ok(None);
        }

        self.update(|run| {
            let Some(action) = run.next()? else {
                return Ok(None);
            };
            let at = self.now();

            if at >= self.terms.window_us() {
                run.stop = Some(Stop::Expired);
                return Ok(None);
            }

            let index = run.attempts.len();
            let intent = action.intent(run, index, at);
            run.attempts.push(intent.clone());
            Ok(Some((action, intent)))
        })
    }

    pub(in super::super::super) fn execute(
        &self,
        collector: &dyn Collect,
        runner: &mut dyn go::Runner,
    ) -> Result<()> {
        let mut guarded = false;
        let outcome = (|| {
            while let Some((action, intent)) = self.reserve()? {
                match action {
                    Action::Collect(bytes) => self.collect(collector, &intent, &bytes)?,
                    _ => self.evaluate(runner, &intent, &action, &mut guarded)?,
                }
            }

            Ok::<_, Failure>(())
        })();

        if guarded {
            self.close(runner.finish())?;
        }

        outcome?;
        self.update(|run| {
            ensure(run.accounted(), "missing receipt or disposal")?;
            let now = self.now();

            if now >= self.terms.window_us() {
                run.stop.get_or_insert(Stop::Expired);
            }

            run.settled_us = Some(now);
            Ok(())
        })
    }

    fn collect(&self, collector: &dyn Collect, intent: &Intent, bytes: &[u8]) -> Result<()> {
        let start = Instant::now();
        let end = (intent.at_us + self.terms.setup.scan_ms * 1000).min(self.terms.window_us());
        let window = intent.at_us..end;
        let now = self.now();
        let expired = || !window.contains(&self.now());

        let scan = if self.signals.cancelled.load(Ordering::Acquire) {
            Scan::Unstarted(Status::Cancelled)
        } else if !window.contains(&now) {
            Scan::Unstarted(Status::Timeout)
        } else {
            let until = start + Duration::from_micros(end - now);
            match Local::in_dir(
                &self.signals.cancelled,
                until,
                self.lock.dir(),
                std::ffi::OsStr::new(""),
            ) {
                Ok(local) => collector.scan(bytes, local.with_expiry(&expired)),
                Err(error) => Scan::Unstarted(error.into()),
            }
        };

        let at_us = self.now();

        let (started, capture) = match scan {
            Scan::Settled(capture) => (true, capture),
            Scan::Unstarted(reason) => (false, Capture::stopped(reason)),
            Scan::Unsettled(partial) => {
                self.loss(intent, Cause::LostCollector(partial), at_us)?;
                return Err(Failure::Missing);
            }
        };

        self.update(|run| {
            let current = pending(run, intent)?;
            current.receipt = Some(Receipt {
                at_us,
                outcome: Outcome::Scan(Collection { started, capture }),
            });
            Ok(())
        })
    }

    fn loss(&self, intent: &Intent, cause: Cause, at_us: u64) -> Result<()> {
        self.update(|run| {
            pending(run, intent)?
                .loss
                .get_or_insert(Loss { at_us, cause });
            Ok(())
        })
    }
}

fn refused(_: Failure) -> Error {
    invalid(
        "Experiment unavailable or interrupted. Inspect experiment evidence before any new decision",
    )
}

fn pending<'a>(run: &'a mut Run, intent: &Intent) -> Result<&'a mut Intent> {
    run.attempts
        .last_mut()
        .filter(|i| i.id == intent.id && i.receipt.is_none())
        .ok_or(Failure::Missing)
}

pub(super) fn recover(db: &mut Connection) -> Result<()> {
    if !journal::installed(db)? {
        return Ok(());
    }

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut history = History::read(&tx)?;

    if history.active().is_none() {
        return Ok(());
    }

    let free = history.update(&tx, |run| {
        // The same recovery path runs after a live owner's worker reports
        // a loss. Do not manufacture an owner crash in that case.
        if run.attempts.last().is_none_or(|a| a.loss.is_none())
            && !matches!(run.disposal, Some(Disposal::Lost(_)))
        {
            run.stop.get_or_insert(Stop::OwnerLost);
        }

        if run.accounted() {
            // Recovery may follow a reboot. Never reuse the old boot clock.
            let wall = store::now_ms()?
                .saturating_sub(run.grant.terms.issued_ms)
                .saturating_mul(1000);
            run.settled_us = Some(wall.max(run.latest()?));
        }

        Ok(!run.held())
    })?;
    tx.commit()?;
    ensure(free, "uncertain effects or disposal")
}
