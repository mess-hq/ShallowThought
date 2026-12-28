//! Damage retained evidence without consulting current controls. A
//! readable v2 bundle for the very same preparation can still be wrong.

use super::*;
use double::Fault;
use owner::Ticket;

#[test]
fn an_invalid_reply_cannot_settle_the_effect_or_release_the_slot() {
    for (at, fault) in [
        (0, Fault::MissingArtifact),
        (1, Fault::MissingArtifact),
        (1, Fault::WrongArtifact),
        (1, Fault::WrongInput),
        (1, Fault::WrongGrant),
    ] {
        let home = Home::new(CORRECTED);
        let owner = home.owner();
        let consent = home.consent();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        double.fault = Some((at, fault));
        assert!(
            owner.drive(&ticket, &mut double, |_| Ok(())).is_err(),
            "{fault:?}"
        );
        assert_eq!(double.calls.len(), at + 1);
        drop(owner);

        for _ in 0..2 {
            let successor = home.owner();
            let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
            assert!(read.result.is_none() && read.state.pending());
            assert!(read.report().contains("Rejected reply retained"));
            assert_eq!(read.state.intents.len(), at + 1);
            assert!(matches!(&read.state.end, Some(End::Rejected { raw, .. })
                if Some(raw) == double.last.as_ref()));
            assert_eq!(home.counts(), (1, 6, 1));
            assert!(!idle(&home.lab.db()).unwrap());
            assert!(successor.admit(&consent).is_err());
            assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
            assert_eq!(double.calls.len(), at + 1);
        }
    }
}

#[test]
fn the_right_attempt_id_cannot_send_another_input_artifact_or_program() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let consent = home.consent();
    let ticket = owner.admit(&consent).unwrap();
    let mut double = simulated_runner();
    let program = &consent.record.terms.assignment.programs[0];
    let trial = &program.runs[0];
    owner
        .drive(&ticket, &mut double, |point| {
            if point == Point::BeforeIntent(1) {
                let state = State::load(&home.lab.db(), &ticket.preparation, &ticket.id)?;
                let build = state.intents[0].receipt.as_ref().unwrap();
                let execution =
                    crate::experiment::execution::Record::decode(build.raw.as_bytes()).unwrap();
                let request = controls::Request {
                    attempt: &trial.attempt,
                    source_sha256: &program.source_sha256,
                    input_sha256: Some(&trial.input_sha256),
                    artifact: execution.artifact_sha256.as_deref(),
                };
                let before = home.lab.saved();

                for changed in [
                    controls::Request {
                        source_sha256: &trial.input_sha256,
                        ..request
                    },
                    controls::Request {
                        artifact: None,
                        ..request
                    },
                    controls::Request {
                        artifact: Some(&program.source_sha256),
                        ..request
                    },
                    controls::Request {
                        input_sha256: Some(&program.source_sha256),
                        ..request
                    },
                ] {
                    assert!(matches!(
                        owner.intent(&ticket, changed),
                        Err(Failure::Refused("wrong execution request"))
                    ));
                    assert_eq!(home.lab.saved(), before);
                }
            }

            Ok(())
        })
        .unwrap();
    assert_eq!(double.calls.len(), 6);
}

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
fn damage_to_the_newest_preparation_cannot_dispatch_or_refund_a_grant() {
    let home = Home::new(CORRECTED);
    let lab = &home.lab;
    let consent = home.consent();
    let owner = home.owner();
    let id = &consent.record.terms.preparation;
    let db = lab.db();
    let original: Vec<u8> = db
        .query_row("SELECT body FROM preparations WHERE id=?", [id], |row| {
            row.get(0)
        })
        .unwrap();

    let write = |bytes: &[u8]| {
        assert_eq!(
            db.execute("UPDATE preparations SET body=? WHERE id=?", (bytes, id))
                .unwrap(),
            1
        );
    };

    write(b"{}");
    assert!(home.preview().is_err());
    assert!(owner.admit(&consent).is_err());
    assert_eq!(home.counts(), (0, 0, 0));
    write(&original);
    let ticket = owner.admit(&consent).unwrap();
    let mut double = simulated_runner();
    write(b"{}");
    assert!(owner.drive(&ticket, &mut double, |_| Ok(())).is_err());
    assert!(double.calls.is_empty());
    assert_eq!(home.counts(), (1, 6, 0));
    write(&original);
    let state = reopen(&lab.home, id, &ticket.id).unwrap();
    assert_eq!(state.state.end, Some(End::Retired));
    assert!(state.result.is_none() && state.state.intents.is_empty());
    assert!(owner.admit(&consent).is_err());
    assert!(owner.drive(&ticket, &mut double, |_| Ok(())).is_err());
    assert!(double.calls.is_empty());
}

#[test]
fn an_unreadable_previous_bundle_blocks_the_next_confirmation() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let settled = settled(&home, &owner, &mut double);
    let later = home.consent();
    let bytes = bundle(&home, &settled.id);
    replace(&home, &settled.id, b"{}");
    assert!(home.preview().is_err());
    assert!(owner.admit(&later).is_err());
    assert_eq!(home.counts(), (1, 6, 0));
    assert_eq!(double.calls.len(), 6);
    replace(&home, &settled.id, &bytes);
    let good = State::load(&home.lab.db(), &settled.preparation, &settled.id).unwrap();
    let mut changed = State::load(&home.lab.db(), &settled.preparation, &settled.id).unwrap();
    changed.intents[1].receipt.as_mut().unwrap().raw.push(' ');
    write_state(&home, &changed);
    assert!(home.preview().is_err());
    write_state(&home, &good);
    assert!(owner.admit(&later).is_ok());
}

#[test]
fn changed_prior_evidence_stops_work_without_losing_an_inflight_receipt() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let mut double = simulated_runner();
    let old = settled(&home, &owner, &mut double);
    let bytes = bundle(&home, &old.id);
    let ticket = owner.admit(&home.consent()).unwrap();
    let outcome = owner.drive(&ticket, &mut double, |point| {
        if point == Point::Delivery(0) {
            replace(&home, &old.id, b"{}");
        }

        Ok(())
    });
    assert!(outcome.is_err());
    assert_eq!(double.calls.len(), 7);
    replace(&home, &old.id, &bytes);
    let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
    assert_eq!(read.state.end, Some(End::Retired));
    assert!(read.result.is_none() && !read.current);
    let receipt = read.state.intents[0].receipt.as_ref().unwrap();
    assert!(receipt.late);
    assert_eq!(receipt.raw.as_bytes(), double.last.as_deref().unwrap());
    assert_eq!(home.counts(), (2, 12, 0));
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
