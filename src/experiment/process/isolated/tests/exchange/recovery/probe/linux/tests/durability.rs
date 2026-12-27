//! Hold up the evidence writer while the real control finishes. Check
//! which durable copy of the receipt survives each failure.

use std::sync::mpsc;

use super::*;

#[test]
fn output_failure_still_reopens_the_journal() {
    dedicated("output");
}

#[test]
fn failed_progress_write_retains_the_journal() {
    dedicated("progress");
}

#[test]
fn disposal_waits_for_both_durable_reopens() {
    dedicated("confirmed");
}

pub(super) fn exercise(failure: Stage) {
    let mut report = Report::new(examples::plan(b"durable"));
    report.rechecked = Some(examples::suitable());
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("attempt");
    fs::create_dir(&dir).unwrap();
    let (ready, queued) = mpsc::channel();
    let durable = AtomicBool::new(false);
    let mut saved = None;
    let result = progress::series(
        &mut report,
        |r| {
            let row = &r.rows[0];

            if let Some(Entry {
                event: Event::Reopened(_),
                ..
            }) = row.events.last()
            {
                let count = reopens(row);

                if count == 1 {
                    // Delay the first save until both reopens are queued
                    // and the worker is ready to dispose of the private tree.
                    queued.recv_timeout(Duration::from_secs(10)).unwrap();
                    check_journal(&dir, &row.ticket);
                }

                if failure == Stage::Evidence {
                    return Err(io::Error::other("injected persistence failure"));
                }

                if count == 2 {
                    durable.store(true, Ordering::Release);
                }
            }

            saved = Some(r.clone());
            Ok(())
        },
        |ticket, log| {
            assert_eq!(ticket.case, Case::Healthy);
            let surface = Double {
                dir: &dir,
                group: AtomicI32::new(0),
                fail: None,
                sampling: None,
                kill: File::create_new(dir.join("stop")).unwrap(),
            };
            log.record(Event::Controls(examples::controls(ticket.case)));
            let result = measure::run(&surface, &dir, None, ticket, log, |owner| {
                if failure == Stage::Output {
                    return Err(io::Error::other("injected output error"));
                }

                owner.output()
            });
            drop(surface);
            ready.send(()).unwrap();
            finish(result, log, |log| {
                assert!(durable.load(Ordering::Acquire));
                log.record(Event::GroupRemoved);
                fs::remove_dir_all(&dir)?;
                log.record(Event::TreeRemoved);
                Ok(())
            })?;
            // Simulate loss of the guard after just the first complete row.
            Err(Stage::InterruptedGuard)
        },
    );
    let saved = saved.unwrap();
    assert_eq!(result, Err(failure));
    assert_eq!(report.rows.len(), 1);
    assert_eq!(reopens(&report.rows[0]), 2);
    assert!(
        examples::reopen(&saved)
            .unwrap()
            .contains("HOLD · unverified")
    );

    if failure == Stage::Evidence {
        assert_eq!(reopens(&saved.rows[0]), 0);
        check_journal(&dir, &report.attempts[0]);
    } else {
        assert_eq!(reopens(&saved.rows[0]), 2);
        assert!(!dir.exists());
    }
}

fn reopens(row: &Row) -> usize {
    row.events
        .iter()
        .filter(|e| {
            matches!(
                &e.event,
                Event::Reopened(j) if j.new_work_held && matches!(&j.receipt,
                    ReceiptState::Completed(receipt) if receipt.ticket == row.ticket)
            )
        })
        .count()
}

fn check_journal(dir: &Path, ticket: &Ticket) {
    let saved = Snapshot::inspect(dir).unwrap();
    let current = saved.current().unwrap();
    assert!(!saved.damaged && current.held());
    assert_eq!(current.probe.as_ref().unwrap().ticket, *ticket);
}
