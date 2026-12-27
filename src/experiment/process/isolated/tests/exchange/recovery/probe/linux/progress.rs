//! Persist each ordered prefix off the watchdog thread. A crash leaves
//! either the previous complete prefix or its successor, always on hold
//! until the guard has finished the series and exited successfully.

use std::sync::RwLock;
use std::sync::mpsc::{self, Receiver, Sender};

use super::*;

pub(super) const NAME: &str = "guard.json";

pub(super) enum Update {
    Fact(Event),
    Stopping(Cause, Option<Sample>, Receiver<bool>),
    Confirm(Sender<Observed>),
}

impl Update {
    pub fn resolve(self, failed: bool) -> Option<Event> {
        match self {
            Self::Fact(event) => Some(event),
            Self::Stopping(cause, sample, sent) => Some(Event::Stop {
                cause,
                sample,
                sent: sent.recv().unwrap_or(false),
            }),
            Self::Confirm(reply) => {
                let result = if failed { Err(Stage::Evidence) } else { Ok(()) };
                let _ = reply.send(result);
                None
            }
        }
    }
}

// Only publication of a failed save takes the write lock. The timer
// never waits for the sink. Contention with a failure also closes the gate.
#[derive(Default)]
struct Failure(RwLock<bool>);

impl Failure {
    fn publish(&self) {
        if let Ok(mut failed) = self.0.write() {
            *failed = true;
        }
    }

    fn published(&self) -> bool {
        self.0.try_read().map_or(true, |failed| *failed)
    }
}

pub(super) struct Log {
    events: Sender<Update>,
    failure: Arc<Failure>,
}

impl Log {
    pub fn channel() -> (Self, Receiver<Update>) {
        let (events, rx) = mpsc::channel();
        (
            Self {
                events,
                failure: Arc::default(),
            },
            rx,
        )
    }

    pub fn record(&self, event: Event) {
        self.send(Update::Fact(event));
    }

    pub fn stop(&self, cause: Cause, sample: Option<Sample>, stop: impl FnOnce() -> bool) -> bool {
        // The child can be reaped before the control write returns. Queue
        // the request first, then complete it without waiting for the sink.
        let (result, sent) = mpsc::channel();
        self.send(Update::Stopping(cause, sample, sent));
        let ok = stop();
        let _ = result.send(ok);
        ok
    }

    pub fn confirm_saved(&self) -> Observed {
        let (confirm, saved) = mpsc::channel();
        self.send(Update::Confirm(confirm));
        saved.recv().unwrap_or(Err(Stage::Evidence))
    }

    pub fn failed(&self) -> bool {
        self.failure.published()
    }

    pub fn try_gate(&self, send: impl FnOnce() -> io::Result<()>) -> bool {
        // Keep the read guard through the single nonblocking send. Sampling,
        // logging, persistence and termination must all stay outside it.
        let Ok(failed) = self.failure.0.try_read() else {
            return false;
        };

        !*failed && send().is_ok()
    }

    fn send(&self, update: Update) {
        if self.events.send(update).is_err() {
            self.failure.publish();
        }
    }
}

pub(super) fn save(report: &Report) -> io::Result<()> {
    let mut file = fs::File::create_new("progress.tmp")?;
    file.write_all(&serde_json::to_vec(report)?)?;
    file.sync_all()?;
    fs::rename("progress.tmp", NAME)?;
    fs::File::open(".")?.sync_all()
}

pub(super) fn series(
    report: &mut Report,
    mut persist: impl FnMut(&Report) -> io::Result<()>,
    attempt: impl Fn(&Ticket, &Log) -> Observed + Sync,
) -> Observed {
    let version = report.validate().map_err(|_| Stage::Evidence)?;

    if version != Version::V3 || !report.rows.is_empty() {
        return Err(Stage::Evidence);
    }

    for ticket in report.attempts.clone() {
        report.rows.push(Row::new(ticket.clone()));
        persist(report).map_err(|_| Stage::Evidence)?;
        let (log, rx) = Log::channel();
        let failure = Arc::clone(&log.failure);
        let work = &attempt;
        let status = std::thread::scope(|scope| {
            let guard = scope.spawn(move || work(&ticket, &log));

            for update in rx {
                let Some(event) = update.resolve(failure.published()) else {
                    continue;
                };
                report.rows.last_mut().unwrap().record(event);

                if persist(report).is_err() {
                    failure.publish();
                }
            }

            guard.join().map_err(|_| Stage::InterruptedGuard)?
        });

        status?;

        if failure.published() || report.rows.last().unwrap().check(version).is_err() {
            return Err(Stage::Evidence);
        }
    }

    Ok(())
}

#[test]
fn a_gate_write_and_publication_of_failure_are_mutually_exclusive() {
    use std::sync::TryLockError;

    let (log, _events) = Log::channel();
    assert!(log.try_gate(|| {
        assert!(matches!(
            log.failure.0.try_write(),
            Err(TryLockError::WouldBlock)
        ));
        Ok(())
    }));
    let publishing = log.failure.0.write().unwrap();
    assert!(!log.try_gate(|| panic!("send during failure")));
    drop(publishing);
    log.failure.publish();
    assert!(!log.try_gate(|| panic!("send after failure")));
}

#[test]
fn a_failed_control_or_interruption_retains_the_prefix_and_stops_the_series() {
    use super::super::tests as examples;

    for cut in [0, 3] {
        let mut report = Report::new(examples::plan(b"interruption"));
        report.rechecked = Some(examples::suitable());
        let stopped = report.attempts[cut].clone();
        let mut last = None;
        let status = series(
            &mut report,
            |r| {
                last = Some(r.clone());
                Ok(())
            },
            |ticket, log| {
                for event in examples::events(ticket) {
                    if ticket == &stopped && event == Event::Released {
                        return Err(Stage::InterruptedGuard);
                    }

                    log.record(event);
                }

                Ok(())
            },
        );
        assert_eq!(status, Err(Stage::InterruptedGuard));
        let saved = last.unwrap();
        assert_eq!(saved.rows.len(), cut + 1);
        assert_eq!(
            saved.rows[cut].events.last().unwrap().event,
            Event::Verified(41)
        );
        assert!(
            examples::reopen(&saved)
                .unwrap()
                .contains("Preserve the directory")
        );
    }

    let mut report = Report::new(examples::plan(b"failed control"));
    report.rechecked = Some(examples::suitable());
    let status = series(
        &mut report,
        |_| Ok(()),
        |ticket, log| {
            assert_eq!(ticket.case, Case::Healthy);

            for event in examples::events(ticket) {
                if !matches!(event, Event::Reopened(_)) {
                    log.record(event);
                }
            }

            Ok(())
        },
    );
    assert_eq!(status, Err(Stage::Evidence));
    assert_eq!(report.rows.len(), 1);
}
