//! A pause between clock reads counts once. A different pause after a
//! confirmed output stop can exhaust the phase budget before its final sample.

use super::*;
use std::time::{Duration, Instant};

enum Delivery {
    Timeout,
    ChangedOutput,
    Premature,
}

struct Drain<'a> {
    id: &'a str,
    clock: &'a AtomicU64,
    pause_us: u64,
    delivery: Delivery,
    closed: bool,
}

impl go::Runner for Drain<'_> {
    fn dispatch(
        &mut self,
        request: controls::Request<'_>,
        _: &str,
        save: &mut dyn FnMut(&go::Row) -> go::Result<()>,
    ) -> go::Result<go::Row> {
        assert_eq!(request.attempt, format!("{}-1", self.id));
        let selection = selection();
        let candidate = &selection.candidate;
        let pins = selection.pins(Mode::Simulated)?;
        let grant = setup().total_ms;
        let base = Instant::now();
        let offset = Cell::new(10_000);
        let sample = || offset.replace(offset.get() + self.pause_us);
        let (since, origin, budget) = candidate.policy.begin_phase(
            true,
            grant,
            || Ok(sample()),
            || base + Duration::from_micros(sample()),
        )?;
        let time = base + Duration::from_micros(50_000);
        let wall = (time.duration_since(origin).as_micros() as u64).max(50_000 - since);
        let mut row = truncated(request, since, wall);
        self.clock.store(51, Ordering::SeqCst);
        assert!(
            save(&row).is_ok(),
            "rejected the real +50 ms drain at +51 ms"
        );
        assert_eq!(since + wall, 50_000);

        // The child is already reaped. Only the empty final reading and
        // the resulting stop reason change while disposal completes.
        self.clock.store(60_051, Ordering::SeqCst);
        let mut final_reading = row.steps[0].after.clone().unwrap();

        if !matches!(self.delivery, Delivery::Premature) {
            final_reading.usage.wall_us = budget.wall_us;
        }

        row.final_reading = Some(final_reading);
        row.stop = Some(go::Stop::Wall);
        row.no_children = true;
        row.leaf_removed = true;
        row.tree_removed = true;
        row.unmounted = true;

        match self.delivery {
            Delivery::Premature => {
                assert!(row.record_until(candidate, &pins, request, grant).is_err());
                assert!(
                    save(&row).is_err(),
                    "accepted a deadline without expired counters"
                );
                return Err(go::Error::Held);
            }
            Delivery::ChangedOutput => row.steps[0].stdout[0] = b'y',
            Delivery::Timeout => {}
        }

        // Both final rows are individually valid. Only one preserves the
        // bytes already acknowledged by the service.
        row.record_until(candidate, &pins, request, grant)?;
        Ok(row)
    }

    fn finish(&mut self) -> go::Result<go::Closed> {
        assert!(!self.closed);
        self.closed = true;
        Ok(go::Closed {
            claim: self.id.into(),
            guard: 123,
            exit: go::Exit::Code(0),
            disposed: true,
        })
    }
}

fn truncated(request: controls::Request<'_>, since: u64, wall: u64) -> go::Row {
    let mut row = measured(request, vec![]);
    row.steps.truncate(1);
    row.since_us = since;
    row.tree = Some(".tho-drain".into());
    row.final_reading = None;
    row.no_children = false;
    row.leaf_removed = false;
    row.unmounted = false;
    row.tree_removed = false;
    let step = &mut row.steps[0];
    step.after.as_mut().unwrap().usage.wall_us = wall;
    step.reaped = Some(go::Exit::Signal(9));
    step.product = None;
    step.capture = Some(go::Capture::BeforeReap);
    step.truncated = true;
    step.stdout = vec![b'x'; 4096];
    step.stdout_discarded = 1;
    row.stop = Some(go::Stop::Output);
    row.output_request = Some(go::OutputRequest {
        at: step.released.clone().unwrap(),
        sent: true,
    });
    row
}

fn drain(pause_us: u64, change: bool) {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let mut guard = Drain {
        id: consent.id(),
        clock: job.clock(),
        pause_us,
        delivery: if change {
            Delivery::ChangedOutput
        } else {
            Delivery::Timeout
        },
        closed: false,
    };
    let result = job.execute(&Scans::default(), &mut guard);
    assert!(guard.closed);
    assert_eq!(result.is_ok(), !change, "{result:?}");
    assert_eq!(slot_free(&lab.db()).is_ok(), !change);
    assert!(claim_experiment(&lock, consent.clone()).is_err());
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(report.contains("1/3 confirmed tool starts"));
    assert!(!report.contains("Verified observations"));
    assert_eq!(report.contains("HOLD"), change);
    assert_eq!(report.contains("Rejected guard evidence"), change);

    if !change {
        assert!(
            report.contains("Timeout") && report.contains("truncated"),
            "{report}"
        );
        assert!(report.contains("cleanup confirmed"));
    }

    let copy = proof::copy(&home);
    let saved = Review::load(copy.path(), lab.read().id()).unwrap();
    assert_eq!(saved.experiment_evidence(copy.path(), false), report);
    let raw = saved.experiment_evidence(copy.path(), true);
    assert!(raw.contains("\"stdout_discarded\":1") && raw.contains("\"output_request\":{"));
    assert!(raw.contains("\"stop\":\"Wall\""));
}

#[test]
fn phase_clock_charges_a_pause_between_samples_once() {
    drain(20_000, false);
}

#[test]
fn wall_expiry_after_output_keeps_both_observations_and_settles() {
    drain(0, false);
}

#[test]
fn a_later_stop_cannot_replace_the_acknowledged_capture() {
    drain(0, true);
}

#[test]
fn qualification_rejects_a_final_stop_without_the_matching_budget_fault() {
    let home = walkthrough();
    let (_lock, consent, job) = super::super::failures::ready(&home);
    let clock = AtomicU64::new(0);
    let mut guard = Drain {
        id: consent.id(),
        clock: &clock,
        pause_us: 0,
        delivery: Delivery::Premature,
        closed: false,
    };
    assert!(job.execute(&mut guard).is_err());
    assert!(guard.closed);
    let read = reopen(&home.lab.home, &home.trust.preparation, consent.id()).unwrap();
    assert!(read.state.pending() && read.state.held() && read.result.is_none());
    let last = read.state.intents[0].progress.as_ref().unwrap();
    assert_eq!(last.stop, Some(go::Stop::Output));
    assert!(last.final_reading.is_none());
    assert!(matches!(read.state.end, Some(End::InvalidGuard { .. })));
}
