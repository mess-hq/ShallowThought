//! Damage retained evidence without consulting current controls. A
//! readable v2 bundle for the very same preparation can still be wrong.

use super::*;
use owner::Ticket;

fn settled(home: &Home, owner: &Owner<'_>, double: &mut Double) -> Ticket {
    let ticket = owner.admit(&home.consent()).unwrap();
    owner.drive(&ticket, double, |_| Ok(())).unwrap();
    ticket
}

fn bundle(home: &Home, id: &str) -> Vec<u8> {
    home.lab
        .db()
        .query_row("SELECT bundle FROM simulations WHERE id=?", [id], |row| {
            row.get(0)
        })
        .unwrap()
}

fn replace(home: &Home, id: &str, bytes: &[u8]) {
    assert_eq!(
        home.lab
            .db()
            .execute("UPDATE simulations SET bundle=? WHERE id=?", (bytes, id))
            .unwrap(),
        1
    );
}

/// Recompute the row checksum so the next read reaches the bound terms
/// and the independent observations instead of just the outer checksum.
fn write_state(home: &Home, state: &State) {
    let id = &state.consent.terms.id;
    let bytes = serde_json::to_vec(state).unwrap();
    let sha = digest(&bytes);
    let db = home.lab.db();
    assert_eq!(
        db.execute(
            "UPDATE simulations SET body=?,sha256=? WHERE id=?",
            (bytes, &sha, id),
        )
        .unwrap(),
        1
    );
    db.execute("UPDATE simulation_slot SET sha256=? WHERE id=?", (&sha, id))
        .unwrap();
}

#[test]
fn the_settlement_digest_is_specific_to_the_grant_and_preparation() {
    let home = Home::new(ENDPOINTS);
    let owner = home.owner();
    let mut double = simulated_runner();
    let a = settled(&home, &owner, &mut double);
    let b = settled(&home, &owner, &mut double);
    drop(owner);
    let first = bundle(&home, &a.id);
    let second = bundle(&home, &b.id);
    assert_eq!(a.preparation, b.preparation);
    assert_ne!(first, second);
    assert!(controls::replay(&first, &digest(&first)).is_ok());
    assert!(controls::replay(&second, &digest(&second)).is_ok());
    let read = || reopen(&home.lab.home, &a.preparation, &a.id);
    assert!(!read().unwrap().current);
    assert!(
        reopen(&home.lab.home, &b.preparation, &b.id)
            .unwrap()
            .current
    );
    assert!(reopen(&home.lab.home, "another", &a.id).is_err());
    assert!(reopen(&home.lab.home, &a.preparation, "another").is_err());

    let changed = String::from_utf8(first.clone()).unwrap().replacen(
        r#"\"elapsed_ms\":5"#,
        r#"\"elapsed_ms\":6"#,
        1,
    );
    assert_ne!(changed.as_bytes(), first);
    replace(&home, &a.id, changed.as_bytes());
    assert!(matches!(
        read(),
        Err(Failure::Controls(controls::Error::Untrusted))
    ));
    replace(&home, &a.id, &second);
    assert!(matches!(
        read(),
        Err(Failure::Controls(controls::Error::Untrusted))
    ));

    // Even a substituted outer digest cannot transfer the other manifest.
    let mut state = State::load(&home.lab.db(), &a.preparation, &a.id).unwrap();
    state.end = Some(End::Published {
        bundle_sha256: digest(&second),
    });
    write_state(&home, &state);
    assert!(matches!(
        read(),
        Err(Failure::Refused(
            "capture or manifest does not belong to this grant"
        ))
    ));
    assert_eq!(double.calls.len(), 12);
}

#[test]
fn damaged_journal_bytes_cannot_borrow_a_valid_bundle() {
    type Change = fn(&mut State);
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let ticket = settled(&home, &owner, &mut double);
    drop(owner);
    let read = || reopen(&home.lab.home, &ticket.preparation, &ticket.id);
    let good = read().unwrap().state;
    let written = serde_json::to_vec(&good).unwrap();
    let changes: &[Change] = &[
        |s| s.manifest.push(' '),
        |s| s.intents[5].receipt = None,
        |s| s.intents[1].receipt.as_mut().unwrap().raw.push(' '),
        |s| s.intents.swap(1, 2),
        |s| s.intents[0].receipt.as_mut().unwrap().late = true,
        |s| s.end = Some(End::Lost),
        |s| s.consent.terms.assignment.programs[0].runs.reverse(),
        |s| {
            s.consent.terms.guide_sha256.clear();
            s.consent.sha256 = hash(&s.consent.terms).unwrap();
        },
    ];

    for (n, change) in changes.iter().enumerate() {
        let mut state = serde_json::from_slice(&written).unwrap();
        change(&mut state);
        write_state(&home, &state);
        assert!(read().is_err(), "change {n}");
    }

    write_state(&home, &good);
    assert!(read().unwrap().current);
    assert_eq!(double.calls.len(), 6);
}

#[test]
fn a_missing_newest_settlement_never_restores_an_earlier_preview() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let earlier = settled(&home, &owner, &mut double);
    let stale = home.consent();
    let newest = settled(&home, &owner, &mut double);
    home.lab
        .db()
        .execute("DELETE FROM simulations WHERE id=?", [&newest.id])
        .unwrap();
    assert!(home.preview().is_err());
    assert!(owner.admit(&stale).is_err());
    assert!(reopen(&home.lab.home, &earlier.preparation, &earlier.id).is_err());
    assert_eq!(home.counts(), (1, 12, 0));
    assert_eq!(double.calls.len(), 12);
}

#[test]
fn losing_an_owner_binding_or_reservation_blocks_the_next_effect() {
    for fault in ["owner", "terms", "reservation", "slot"] {
        let home = Home::new(CORRECTED);
        let owner = home.owner();
        let mut double = simulated_runner();
        let ticket = owner.admit(&home.consent()).unwrap();
        let db = home.lab.db();
        let result = owner.drive(&ticket, &mut double, |point| {
            if point == Point::BeforeIntent(1) {
                let mut state = State::load(&db, &ticket.preparation, &ticket.id)?;

                match fault {
                    "owner" => state.owner = "other".into(),
                    "terms" => {
                        state.consent.terms.budget.deadline_ms += 1;
                        state.consent.sha256 = hash(&state.consent.terms)?;
                    }
                    "reservation" => {
                        db.execute("DELETE FROM reservations WHERE position=1", [])?;
                    }
                    "slot" => {
                        db.execute("DELETE FROM simulation_slot", [])?;
                    }
                    _ => unreachable!(),
                }

                write_state(&home, &state);
            }

            Ok(())
        });
        assert!(result.is_err(), "{fault}");
        assert_eq!(double.calls.len(), 1);
        assert!(!idle(&db).unwrap());
    }
}
