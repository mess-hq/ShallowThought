//! An older owner cannot see an isolated hold, even if its client
//! already disconnected. Seal the home version in the same transaction.

use super::*;
use crate::experiment::planning;
use rusqlite::Connection;

#[test]
fn synthetic_measurements_traverse_the_isolated_terms_and_recheck_installation() {
    // Use a disposable journal and inject both dependencies. No command
    // reaches the system runner, and this identity can never be installed.
    let home = walkthrough();
    let lab = &home.lab;
    let check = |_: &std::path::Path| Ok(selection());
    let screen = Preview::check(&lab.home, &lab.read(), check).unwrap();
    let consent = session::scripted_qualification(&lab.home, screen, &["4824821"])
        .0
        .unwrap();
    let consent = through_service(&consent);
    let b = consent.record.terms.boundary.as_ref().unwrap();

    let policy = |available| {
        Policy::installed(
            &lab.home,
            b.issued_ms,
            b.issued_tick,
            selection(),
            available,
        )
        .unwrap()
    };

    let lock = Arc::new(HomeLock::held(&lab.home));

    let admit = |p| {
        Job::claim(
            &lock,
            &consent,
            &"a".repeat(32),
            p,
            Signals::system().unwrap(),
        )
    };

    let before = lab.saved();
    assert!(admit(policy(|_| Err("removed"))).is_err());
    assert_eq!(lab.saved(), before);
    assert!(!storage::held(&lab.db()).unwrap());
    assert_eq!(lab.version(), 8);
    assert!(protocol_18_accepts(&lab.db()));
    let job = admit(policy(check)).unwrap();
    assert_eq!(lab.version(), 9);

    let interrupted = std::cell::RefCell::new(None);

    let capture = |row: &mut go::Row| {
        if row.input_sha256.is_none() {
            interrupted.replace(Some(proof::copy(&home)));
        }

        Ok(())
    };

    let mut driver = Synthetic {
        claim: consent.id().to_owned(),
        origin: Some(b.origin()),
        change: Some(&capture),
        ..Default::default()
    };
    job.execute(&mut driver).unwrap();
    assert_eq!(driver.inputs.len(), 17);
    assert_eq!(driver.attempts.len(), 18);
    assert!(driver.closed);
    drop(job);
    drop(lock);
    let partial = interrupted.borrow_mut().take().unwrap();
    interrupted_home(partial.path(), &home, consent.id());
    settled_home(&home);
    let copy = proof::copy(&home);
    let mut expected = None;

    for _ in 0..2 {
        let reading = reopen(copy.path(), &home.trust.preparation, consent.id()).unwrap();
        assert_eq!(
            reading.state.consent.terms.assignment.pins.mode,
            Mode::Isolated
        );
        assert!(reading.current && !reading.state.held());
        let Some(End::Published { bundle_sha256 }) = reading.state.end else {
            panic!("expected an offline bundle")
        };
        assert_eq!(
            expected.get_or_insert_with(|| bundle_sha256.clone()),
            &bundle_sha256
        );
        assert_eq!(driver.attempts.len(), 18);
    }
}

// Protocol 18 checks this exact range before opening planning history.
fn protocol_18_accepts(db: &Connection) -> bool {
    let version: i64 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    (0..=8).contains(&version)
}

fn interrupted_home(path: &std::path::Path, home: &Home, id: &str) {
    let db = Connection::open(path.join("drafts.sqlite3")).unwrap();
    assert!(!protocol_18_accepts(&db));
    let proposal = &home.lab.proposal;
    let read = || Review::load(path, proposal).unwrap();
    assert!(read().cancellable().is_none());
    assert!(slot_free(&db).is_err());

    for _ in 0..2 {
        let lock = HomeLock::held(path);
        assert!(planning::reconcile(&lock).is_some());
        assert!(!idle(&db).unwrap());
        let live = read();
        assert!(live.cancellable().is_none() && live.unsettled().is_none());
        assert!(live.evaluator(None, Part::Checks).contains("owner lost"));
        let state = reopen(path, &home.trust.preparation, id).unwrap().state;
        assert!(state.held() && state.pending());
        assert_eq!(state.intents.len(), 1);
    }

    read()
        .confirm(Choice::Withdraw, false)
        .unwrap()
        .commit(path)
        .unwrap();
    assert!(
        read()
            .evaluator(Some(1), Part::History)
            .contains("Slot held")
    );
    assert!(!protocol_18_accepts(&db) && slot_free(&db).is_err());
}

fn settled_home(home: &Home) {
    let db = home.lab.db();
    assert!(!protocol_18_accepts(&db));
    assert!(idle(&db).unwrap());
    for damage in [
        "UPDATE simulations SET bundle=NULL",
        "DELETE FROM reservations",
        "DROP TABLE simulations; DROP TABLE simulation_slot; DROP TABLE reservations",
    ] {
        let copy = proof::copy(home);
        let db = Connection::open(copy.path().join("drafts.sqlite3")).unwrap();
        db.execute_batch(damage).unwrap();
        assert!(!idle(&db).unwrap(), "{damage}");
        assert!(slot_free(&db).is_err());
        let owner = HomeLock::held(copy.path());
        assert!(planning::reconcile(&owner).is_some());
    }
}
