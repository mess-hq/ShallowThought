//! Stop the real journal owner at a named boundary. Another connection
//! can commit while it waits. The double separately counts every dispatch.

use std::sync::mpsc::sync_channel;
use std::thread;
use std::time::Duration;

use super::*;
use owner::Ticket;

pub(super) fn pause_at(
    owner: &Owner<'_>,
    ticket: &Ticket,
    double: &mut Double,
    point: Point,
    act: impl FnOnce(),
) -> Result<()> {
    let (arrived, wait) = sync_channel(0);
    let (resume, release) = sync_channel(0);
    let limit = Duration::from_secs(15);
    thread::scope(|scope| {
        let running = scope.spawn(move || {
            owner.drive(ticket, double, |here| {
                if here == point {
                    arrived.send(()).unwrap();
                    release.recv_timeout(limit).unwrap();
                }

                Ok(())
            })
        });
        wait.recv_timeout(limit).unwrap();
        act();
        resume.send(()).unwrap();
        running.join().unwrap()
    })
}

#[test]
fn withdrawal_is_ordered_against_each_intent_and_publication() {
    for (point, dispatched, late) in [
        (Point::BeforeIntent(0), 0, false),
        (Point::Intent(0), 1, true),
        (Point::Delivery(0), 1, true),
        (Point::BeforeIntent(1), 1, false),
        (Point::Intent(1), 2, true),
        (Point::Delivery(2), 3, true),
        (Point::Publication, 6, false),
    ] {
        let home = Home::new(ENDPOINTS);
        let lab = &home.lab;
        let consent = home.consent();
        let owner = home.owner();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        let result = pause_at(&owner, &ticket, &mut double, point, || {
            lab.decide(Choice::Withdraw);
            assert!(!idle(&lab.db()).unwrap());

            if matches!(point, Point::Delivery(_)) {
                // A second drive cannot close the first one's pending
                // intent, even when that grant has just been withdrawn.
                let mut duplicate = simulated_runner();
                let before = lab.saved();
                assert!(owner.drive(&ticket, &mut duplicate, |_| Ok(())).is_err());
                assert!(duplicate.calls.is_empty());
                assert!(lab.saved() == before);
            }

            if point == Point::Delivery(2) {
                lab.read()
                    .confirm(Choice::Approve, true)
                    .unwrap()
                    .commit(&lab.home)
                    .unwrap();
                let current = lab.read();
                let now = current.handoff().unwrap();
                assert_eq!(now.revision.sha256, consent.record.terms.basis.plan_sha256);
                assert_ne!(now.decision.id, consent.record.terms.basis.decision);
            }
        });
        assert!(
            matches!(result, Err(Failure::Refused("stopped"))),
            "{point:?}"
        );
        assert_eq!(double.calls.len(), dispatched);
        assert!(owner.admit(&consent).is_err());
        assert!(owner.drive(&ticket, &mut double, |_| Ok(())).is_err());
        assert_eq!(double.calls.len(), dispatched);
        assert_eq!(home.counts(), (1, 6, 0));
        let read = reopen(&lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert!(!read.current && read.result.is_none());
        assert_eq!(read.state.end, Some(End::Retired));
        assert_eq!(read.state.intents.len(), dispatched);
        let mut receipts = read
            .state
            .intents
            .iter()
            .map(|a| a.receipt.as_ref().unwrap());
        assert_eq!(
            receipts.clone().filter(|r| r.late).count(),
            usize::from(late)
        );
        assert_eq!(
            receipts.next_back().map(|r| r.raw.as_bytes()),
            double.last.as_deref()
        );
    }
}

#[test]
fn cancellation_and_expiry_do_not_replenish_any_attempt() {
    for expire in [false, true] {
        for (point, dispatches) in [
            (Point::BeforeIntent(0), 0),
            (Point::Intent(0), 1),
            (Point::Delivery(1), 2),
            (Point::BeforeIntent(3), 3),
            (Point::Publication, 6),
        ] {
            let home = Home::new(CORRECTED);
            let consent = home.consent();
            let owner = home.owner();
            let ticket = owner.admit(&consent).unwrap();
            let mut double = simulated_runner();
            let result = pause_at(&owner, &ticket, &mut double, point, || {
                if expire {
                    home.signals
                        .ms
                        .store(consent.record.terms.budget.deadline_ms, Ordering::SeqCst);
                } else {
                    home.signals.cancel();
                }
            });
            assert!(result.is_err());
            drop(owner);
            let expected = if expire { End::Expired } else { End::Cancelled };

            for _ in 0..2 {
                let successor = home.owner();
                let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
                assert_eq!(read.state.end.as_ref(), Some(&expected));
                assert!(read.result.is_none() && !read.current);
                let lab = &home.lab;
                let progress = lab
                    .read()
                    .last_qualification(&lab.db(), &lab.home)
                    .unwrap()
                    .unwrap();
                let progress = serde_json::to_value(progress).unwrap();

                if progress["attempts"] != progress["receipts"] {
                    assert!(progress["remaining_ms"].is_null());
                } else if expire {
                    assert_eq!(progress["remaining_ms"], 0, "{point:?}");
                }

                assert!(successor.admit(&consent).is_err());
                assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
                assert_eq!(double.calls.len(), dispatches);
                assert_eq!(home.counts(), (1, 6, 0));
            }
        }
    }
}

#[test]
fn waiting_at_confirmation_spends_the_same_deadline_as_dispatch() {
    let home = Home::new(CORRECTED);
    let preview = home.preview().unwrap();
    let deadline = preview.budget.deadline_ms;
    home.signals.ms.store(deadline - 5, Ordering::SeqCst);
    let consent = preview.confirm();
    let owner = home.owner();
    let ticket = owner.admit(&consent).unwrap();
    let mut double = simulated_runner();
    assert!(owner.drive(&ticket, &mut double, |_| Ok(())).is_err());
    assert_eq!(double.calls.len(), 1);
    let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
    let build = read.state.intents[0].receipt.as_ref().unwrap();
    assert_eq!(build.at_ms, deadline);
    assert!(build.late && read.result.is_none());
    assert_eq!(read.state.end, Some(End::Expired));
    assert_eq!(home.counts(), (1, 6, 0));
}

#[test]
fn owner_loss_preserves_the_prefix_and_never_fills_in_a_missing_receipt() {
    for (point, sent, received, held) in [
        (Point::BeforeIntent(0), 0, 0, false),
        (Point::Intent(0), 0, 0, true),
        (Point::Delivery(0), 1, 0, true),
        (Point::BeforeIntent(2), 2, 2, false),
        (Point::Intent(2), 2, 2, true),
        (Point::Delivery(2), 3, 2, true),
        (Point::Publication, 6, 6, false),
    ] {
        interrupted(
            Home::new(ENDPOINTS),
            simulated_runner(),
            point,
            sent,
            received,
            held,
        );
    }
}

#[test]
fn simulated_sweep_recovery() {
    for (point, sent, received, held) in [
        (Point::BeforeIntent(0), 0, 0, false),
        (Point::Intent(2), 2, 2, true),
        (Point::Delivery(2), 3, 2, true),
        (Point::Publication, 18, 18, false),
    ] {
        interrupted(
            sweep::home(LAST),
            sweep::runner(),
            point,
            sent,
            received,
            held,
        );
    }
}

fn interrupted(
    home: Home,
    mut double: Double,
    point: Point,
    sent: usize,
    received: usize,
    held: bool,
) {
    let lab = &home.lab;
    let reservations = home.preview().unwrap().assignment.attempts().count();
    let consent = home.consent();
    let rival = lab.request(&lab.elsewhere()).unwrap();
    let owner = home.owner();
    let ticket = owner.admit(&consent).unwrap();

    let interrupted = owner.drive(&ticket, &mut double, |here| {
        if point == here {
            Err(Failure::Interrupted)
        } else {
            Ok(())
        }
    });
    assert!(matches!(interrupted, Err(Failure::Interrupted)));
    assert_eq!(double.calls.len(), sent);
    println!(
        "SIMULATION ONLY · {point:?} · before recovery · 1 grant · {reservations} reserved · {sent} dispatched · {received} receipts"
    );
    drop(owner);
    let before = reopen(&lab.home, &ticket.preparation, &ticket.id).unwrap();
    assert!(before.state.end.is_none() && before.result.is_none());
    let prefix = json!(before.state.intents);

    for restart in 1..=2 {
        let successor = home.owner();
        let read = reopen(&lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert!(
            read.report()
                .contains(&format!("No verdict · {received} receipts"))
        );
        assert_eq!(read.state.end, Some(End::Lost));
        assert_eq!(json!(read.state.intents), prefix);
        assert_eq!(read.state.held(), held);
        assert_eq!(home.counts(), (1, reservations as i64, i64::from(held)));
        let unused = reservations - received - usize::from(held);
        assert_eq!(read.state.intents.len(), reservations - unused);
        assert!(read.report().contains(&format!("{unused} unused")));
        println!(
            "SIMULATION ONLY · cold restart {restart} · 1 grant · {sent} dispatched · 0 new · {received} receipts · {unused} unused · slot held = {held}"
        );
        assert_eq!(idle(&lab.db()).unwrap(), !held);

        if held {
            assert!(lab.propose(&rival).is_err());
            assert!(home.preview().is_err());
        }

        if matches!(point, Point::Delivery(_)) {
            let last = double.calls.last().unwrap();
            assert!(
                successor
                    .receive(&ticket, last, double.last.as_ref().unwrap())
                    .is_err()
            );
        }

        assert!(successor.admit(&consent).is_err());
        assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
        assert_eq!(double.calls.len(), sent);
    }
}

#[test]
fn an_unknown_cleanup_receipt_keeps_the_slot_after_two_restarts() {
    enum Stop {
        Withdraw,
        Expire,
        Cancel,
    }

    for (n, stop) in [
        (0, None),
        (2, None),
        (2, Some(Stop::Withdraw)),
        (2, Some(Stop::Expire)),
        (2, Some(Stop::Cancel)),
    ] {
        let home = Home::new(CORRECTED);
        let rival = home.lab.request(&home.lab.elsewhere()).unwrap();
        let consent = home.consent();
        let owner = home.owner();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        double.uncertain = Some(n);
        let result = pause_at(
            &owner,
            &ticket,
            &mut double,
            Point::Delivery(n),
            || match stop {
                Some(Stop::Withdraw) => {
                    home.lab.decide(Choice::Withdraw);
                }
                Some(Stop::Expire) => home
                    .signals
                    .ms
                    .store(consent.record.terms.budget.deadline_ms, Ordering::SeqCst),
                Some(Stop::Cancel) => home.signals.cancel(),
                None => {}
            },
        );
        assert_eq!(double.calls.len(), n + 1);
        assert_eq!(home.counts(), (1, 6, 1));
        assert!(result.is_err());
        drop(owner);
        let read = || reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
        let before = read();
        assert!(before.report().contains("Cleanup unknown"));
        let last = before.state.intents[n].receipt.as_ref().unwrap();
        assert_eq!(last.raw.as_bytes(), double.last.as_ref().unwrap());
        assert_eq!(last.late, stop.is_some());
        assert!(before.result.is_none());

        for _ in 0..2 {
            let successor = home.owner();
            let after = read();
            assert_eq!(after.report(), before.report());
            assert_eq!(json!(after.state.intents), json!(before.state.intents));
            assert!(after.state.held() && after.result.is_none());
            assert!(home.lab.propose(&rival).is_err());
            assert!(home.preview().is_err());
            assert!(successor.admit(&consent).is_err());
            assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
            assert_eq!(double.calls.len(), n + 1);
        }
    }
}

#[test]
fn a_lost_preparation_head_or_an_edit_retires_committed_work() {
    for edit in [false, true] {
        let home = Home::new(CORRECTED);
        let lab = &home.lab;
        let consent = home.consent();
        let owner = home.owner();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        let result = pause_at(&owner, &ticket, &mut double, Point::Delivery(1), || {
            if edit {
                lab.edit_preference();
            } else {
                lab.db()
                    .execute("DELETE FROM preparation_heads", [])
                    .unwrap();
            }
        });
        assert!(result.is_err());
        assert_eq!(double.calls.len(), 2);
        assert_eq!(home.counts(), (1, 6, 0));
        let read = reopen(&lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert_eq!(read.state.end, Some(End::Retired));
        assert!(read.state.intents[1].receipt.as_ref().unwrap().late);
        assert!(read.result.is_none());

        if !edit {
            lab.db()
                .execute(
                    "INSERT INTO preparation_heads SELECT proposal,id,number FROM preparations",
                    [],
                )
                .unwrap();
        }

        assert!(owner.admit(&consent).is_err());
        assert!(owner.drive(&ticket, &mut double, |_| Ok(())).is_err());
        assert_eq!(double.calls.len(), 2);
    }
}
