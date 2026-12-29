//! Competing terminals enter with independent connections and the same
//! prior view. Only the immediate transaction may consume the grant.

use std::sync::{Barrier, mpsc};
use std::thread;

use super::*;

pub(super) fn race<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    let gate = Barrier::new(2);
    thread::scope(|scope| {
        let first = scope.spawn(|| {
            gate.wait();
            a()
        });
        gate.wait();
        let second = b();
        (first.join().unwrap(), second)
    })
}

#[test]
fn duplicate_and_distinct_previews_have_one_winner_even_after_ack_loss() {
    for duplicate in [true, false] {
        let home = Home::new(CORRECTED);
        let first = home.consent();

        let second = if duplicate {
            first.clone()
        } else {
            home.consent()
        };

        assert_eq!(first.record.terms.id == second.record.terms.id, duplicate);
        assert_eq!(first.record.terms.previous, second.record.terms.previous);
        let owner = home.owner();
        let (a, b) = race(|| owner.admit(&first), || owner.admit(&second));
        assert_ne!(a.is_ok(), b.is_ok());
        let winner = a.or(b).unwrap();
        assert_eq!(home.counts(), (1, 6, 1));

        // The client disconnects before the acknowledgment. Its absence
        // neither cancels the owner's work nor permits re-submission.
        let (ack, terminal) = mpsc::channel();
        drop(terminal);
        assert!(ack.send(&winner.id).is_err());
        assert!(owner.admit(&first).is_err());
        assert!(owner.admit(&second).is_err());
        let mut double = simulated_runner();
        owner.drive(&winner, &mut double, |_| Ok(())).unwrap();
        assert!(owner.drive(&winner, &mut double, |_| Ok(())).is_err());
        drop(owner);

        let successor = home.owner();
        let before = home.lab.saved();
        assert!(successor.admit(&first).is_err());
        assert!(successor.admit(&second).is_err());
        assert!(successor.drive(&winner, &mut double, |_| Ok(())).is_err());
        assert_eq!(home.lab.saved(), before);
        assert_eq!(home.counts(), (1, 6, 0));
        assert_eq!(double.calls.len(), 6);

        // A new explicit preview must see the previous settlement.
        let fresh = home.consent();
        assert!(fresh.record.terms.previous.is_some());
        assert!(
            fresh
                .record
                .terms
                .assignment
                .attempts()
                .all(|id| !double.calls.iter().any(|old| old == id))
        );
        assert!(successor.admit(&fresh).is_ok());
        assert_eq!(home.counts(), (2, 12, 1));
    }
}

#[test]
fn refreshing_an_old_preview_after_a_competitor_settles_requires_a_new_code() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let winner = home.consent();
    let mut other = home.consent();
    let ticket = owner.admit(&winner).unwrap();
    let mut double = simulated_runner();
    owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();

    // Refresh every term that changed. The person only saw the old state.
    let latest = home.preview().unwrap();
    assert_ne!(other.record.terms.previous, latest.previous);
    other.record.terms.previous = latest.previous.clone();
    other.record.sha256 = hash(&other.record.terms).unwrap();
    assert!(owner.admit(&other).is_err());
    assert_eq!(home.counts(), (1, 6, 0));
    assert_eq!(double.calls.len(), 6);
    let (fresh, _) = latest.confirm(&home, &["4824821"], || {});
    assert!(owner.admit(&fresh.unwrap()).is_ok());
    assert_eq!(home.counts(), (2, 12, 1));
}

#[test]
fn recovery_requires_the_last_lock_descriptor_to_close() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let ticket = owner.admit(&home.consent()).unwrap();
    drop(owner);

    // Model an unrelated fork retaining the open description briefly.
    let file = std::fs::File::open(&home.lab.home).unwrap();
    file.lock().unwrap();
    let inherited = file.try_clone().unwrap();
    drop(file);
    let read = || reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
    assert!(Owner::try_new(&home).unwrap().is_none());
    assert_eq!(read().state.end, None);
    assert_eq!(home.counts(), (1, 6, 1));
    drop(inherited);

    let _successor = home.owner();
    assert_eq!(read().state.end, Some(End::Lost));
    assert_eq!(home.counts(), (1, 6, 0));
}

#[test]
fn a_competing_planning_request_can_only_take_an_empty_slot() {
    let home = Home::new(ENDPOINTS);
    let lab = &home.lab;
    let owner = home.owner();
    let consent = home.consent();
    let planning = lab.request(&lab.elsewhere()).unwrap();
    let (qualification, rival) = race(|| owner.admit(&consent), || lab.propose(&planning));
    assert_ne!(qualification.is_ok(), rival.is_ok());
    assert!(!idle(&lab.db()).unwrap());

    match qualification {
        Ok(ticket) => {
            assert!(lab.propose(&planning).is_err());
            owner
                .drive(&ticket, &mut simulated_runner(), |_| Ok(()))
                .unwrap();
        }
        Err(_) => {
            let mut call = rival.unwrap();
            assert_eq!(home.counts(), (0, 0, 0));
            assert!(owner.admit(&consent).is_err());
            call.record.stop = Some(super::super::Stop::Cancelled);
            call.save().unwrap();
        }
    }

    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn exclusion_works_in_both_orders_for_planning_and_review() {
    let home = Home::new(CORRECTED);
    let lab = &home.lab;
    let owner = home.owner();
    let consent = home.consent();
    let job = lab.request(&lab.elsewhere()).unwrap();
    let mut held = lab.propose(&job).unwrap();
    assert!(owner.admit(&consent).is_err());
    held.record.stop = Some(super::super::Stop::Cancelled);
    held.save().unwrap();

    let question = lab.preview(Role::Ask, "Which list?").unwrap();
    let asking = lab.admit(question).unwrap();
    assert!(owner.admit(&consent).is_err());
    crate::experiment::planning::review::tests::finish(
        &asking,
        json!({"kind":"unknown","reason":"Unspecified."}),
    )
    .unwrap();
    assert_eq!(home.counts(), (0, 0, 0));

    let planned = lab.request(&lab.elsewhere()).unwrap();
    let question = lab.preview(Role::Ask, "Why?").unwrap();
    let ticket = owner.admit(&consent).unwrap();
    assert!(
        lab.propose(&planned)
            .err()
            .unwrap()
            .to_string()
            .contains("holds the execution slot")
    );
    assert!(
        lab.admit(question)
            .err()
            .unwrap()
            .to_string()
            .contains("holds the execution slot")
    );
    assert!(slot_free(&lab.db()).is_err());
    owner
        .drive(&ticket, &mut simulated_runner(), |_| Ok(()))
        .unwrap();
    assert!(lab.propose(&planned).is_ok());
}

#[test]
fn an_abort_after_partial_reservation_rolls_back_every_claim() {
    let home = Home::new(ENDPOINTS);
    let owner = home.owner();
    let consent = home.consent();
    let db = home.lab.db();
    db.execute_batch(
        "CREATE TRIGGER fail_fourth BEFORE INSERT ON reservations WHEN NEW.position=3
         BEGIN SELECT RAISE(ABORT, 'simulated reservation failure'); END;",
    )
    .unwrap();
    let before = home.lab.saved();
    let err = owner.admit(&consent).unwrap_err();
    assert!(err.to_string().contains("simulated reservation failure"));
    assert_eq!(home.lab.saved(), before);
    assert_eq!(home.counts(), (0, 0, 0));
    assert!(idle(&db).unwrap());

    db.execute_batch("DROP TRIGGER fail_fourth").unwrap();
    assert!(owner.admit(&consent).is_ok());
    assert_eq!(home.counts(), (1, 6, 1));
}
