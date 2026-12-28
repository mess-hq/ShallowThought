//! An interrupted grant cannot borrow another build's cleanup. Preserve
//! the original bytes until the private journal can be verified again.

use super::*;

#[test]
fn a_held_slot_cannot_overwrite_an_unexpected_bundle_at_the_next_intent() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let first = settled(&home, &owner, &mut double);
    let foreign = bundle(&home, &first.id);
    let ticket = owner.admit(&home.consent()).unwrap();
    let result = owner.drive(&ticket, &mut double, |point| {
        if point == Point::BeforeIntent(1) {
            replace(&home, &ticket.id, &foreign);
        }

        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(double.calls.len(), 7);
    assert_eq!(home.counts(), (2, 12, 1));
    assert_eq!(bundle(&home, &ticket.id), foreign);
}

#[test]
fn an_unexpected_bundle_blocks_two_successors() {
    interrupted_with(|home, first, current| {
        let id = &current.consent.terms.id;
        replace(home, id, &bundle(home, &first.id));
    });
}

#[test]
fn another_grants_build_receipt_cannot_establish_cleanup_for_two_successors() {
    interrupted_with(|home, first, mut current| {
        let mut prior = State::load(&home.lab.db(), &first.preparation, &first.id).unwrap();
        let foreign = prior.intents[0].receipt.take().unwrap();
        let receipt = current.intents[0].receipt.as_mut().unwrap();
        assert_ne!(receipt.raw, foreign.raw);
        receipt.raw = foreign.raw;
        write_state(home, &current);
    });
}

fn interrupted_with(damage: impl FnOnce(&Home, &Ticket, State)) {
    let home = Home::new(CORRECTED);
    let lab = &home.lab;
    let rival = lab.request(&lab.elsewhere()).unwrap();
    let owner = home.owner();
    let mut double = simulated_runner();
    let first = settled(&home, &owner, &mut double);
    let consent = home.consent();
    let ticket = owner.admit(&consent).unwrap();
    let result = owner.drive(&ticket, &mut double, |point| {
        if point == Point::BeforeIntent(1) {
            return Err(Failure::Interrupted);
        }

        Ok(())
    });
    assert!(matches!(result, Err(Failure::Interrupted)));
    drop(owner);
    let read = || reopen(&lab.home, &ticket.preparation, &ticket.id);
    let original = read().unwrap().state;
    assert_eq!(original.intents.len(), 1);
    assert!(!original.pending());
    damage(&home, &first, read().unwrap().state);
    let damaged = lab.saved();

    for _ in 0..2 {
        assert!(read().is_err());
        assert!(Owner::new(&home).is_err());
        assert!(lab.propose(&rival).is_err());
        assert_eq!(home.counts(), (2, 12, 1));
        assert!(lab.saved() == damaged);
        assert_eq!(double.calls.len(), 7);
    }

    // Restore the test's exact interrupted prefix. Verified cleanup frees
    // the slot but the original grant and its build remain spent.
    write_state(&home, &original);
    lab.db()
        .execute(
            "UPDATE simulations SET bundle=NULL WHERE id=?",
            [&ticket.id],
        )
        .unwrap();
    let successor = home.owner();
    let recovered = read().unwrap();
    assert_eq!(recovered.state.end, Some(End::Lost));
    assert!(recovered.result.is_none());
    assert_eq!(json!(recovered.state.intents), json!(original.intents));
    assert_eq!(home.counts(), (2, 12, 0));
    assert!(successor.admit(&consent).is_err());
    assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
    assert_eq!(double.calls.len(), 7);
    assert!(lab.propose(&rival).is_ok());
}
