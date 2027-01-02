//! Negative and interrupted work retains evidence. Never resume after a loss.

use super::*;

#[test]
fn failed_scan_and_mismatched_pair_stop_before_more_work() {
    let (home, lock) = reviewed();
    let lab = &home.lab;

    for count in [1, 2] {
        let confirmation = grant(&home).unwrap();
        let job = claim_experiment(&lock, confirmation).unwrap();
        let scans = Scans {
            change: Some(&|i, reply| {
                if count == 1 {
                    reply["observation"]["identity_check"] = json!(false);
                } else if i == 1 {
                    reply["observation"]["allocated_bytes"] = json!(8192);
                }
            }),
            ..Default::default()
        };
        let mut guard = Guard::default();
        job.execute(&scans, &mut guard).unwrap();
        assert_eq!(scans.calls.get(), count);
        assert_eq!(guard.calls, 0);
        assert!(idle(&lab.db()).unwrap());
    }

    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(report.contains("automount checks lost"));
    assert!(report.contains("paired allocated totals differ"));
    assert!(!report.contains("Verified observations"));
}

#[test]
fn a_withdrawal_mid_scan_keeps_the_receipt_but_permits_no_second_scan() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let job = claim_experiment(&lock, grant(&home).unwrap()).unwrap();

    let change = |_: usize, _: &mut Value| {
        lab.decide(Choice::Withdraw);
        job.watch();
    };

    let scans = Scans {
        change: Some(&change),
        ..Default::default()
    };
    job.execute(&scans, &mut Guard::default()).unwrap();
    assert_eq!(scans.calls.get(), 1);
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(
        report.contains("Retired") && report.contains("1/4"),
        "{report}"
    );
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn lost_owner_without_a_launch_witness_leaves_an_unknown_charge() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    claim_experiment(&lock, consent.clone())
        .unwrap()
        .drop_after_scan_intent();
    assert!(experiment::recover(&mut lab.db()).is_err());
    // A successor holds the home lock after recovery. That does not mean
    // the worker which recorded the intent is still running.
    assert!(matches!(
        lab.read()
            .experiment_progress(&lab.db(), &lab.home)
            .unwrap(),
        experiment::Progress::Recorded {
            state: experiment::Settlement::Unresolved,
            sha256: None,
            ..
        }
    ));
    let report = lab.read().experiment_evidence(&lab.home, false);

    for fact in ["OwnerLost", "possible charge", "0/4 confirmed", "HOLD"] {
        assert!(report.contains(fact), "{report}");
    }

    assert!(!report.contains("LostCollector"));
    assert!(lab.read().cancellable().is_none());
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(slot_free(&lab.db()).is_err());
}

#[test]
fn collector_loss_is_not_a_cleanup_receipt() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let scans = Scans {
        lose: true,
        ..Default::default()
    };
    assert!(job.execute(&scans, &mut Guard::default()).is_err());
    assert_eq!(scans.calls.get(), 1);
    drop(job);
    assert!(experiment::recover(&mut lab.db()).is_err());
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(slot_free(&lab.db()).is_err());
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(
        report.contains("1/4 confirmed") && report.contains("LostCollector"),
        "{report}"
    );
    assert!(!report.contains("private cleanup failure"));
    assert!(!report.contains("OwnerLost"));
    assert!(lab.read().cancellable().is_none());
    assert!(report.contains("HOLD") && !report.contains("Verified observations"));

    let copy = proof::copy(&home);
    let saved = Review::load(copy.path(), lab.read().id()).unwrap();
    assert_eq!(saved.experiment_evidence(copy.path(), false), report);
    let raw = saved.experiment_evidence(copy.path(), true);

    for bytes in [b"first".as_slice(), b"second".as_slice()] {
        assert!(raw.contains(&serde_json::to_string(bytes).unwrap()));
    }

    assert!(raw.contains("private cleanup failure") && raw.contains("\"receipt\":null"));
    let hold = crate::experiment::planning::reconcile(&lock)
        .unwrap()
        .to_string();
    assert!(
        hold.contains(lab.read().draft()) && hold.contains("experiment evidence"),
        "{hold}"
    );
}

#[test]
fn forged_quantity_or_lost_disposal_or_foreign_row_cannot_publish() {
    for case in [
        "forged",
        "lost",
        "rejected",
        "reused",
        "future",
        "future-end",
    ] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let mut guard = Guard {
            clock: Some(job.clock()),
            id: consent.id().to_owned(),
            future: case == "future",
            future_end: case == "future-end",
            forged: case == "forged",
            lost: case == "lost",
            rejected: case == "rejected",
            reused: case == "reused",
            ..Default::default()
        };
        let outcome = job.execute(&Scans::default(), &mut guard);
        assert_eq!(outcome.is_ok(), guard.forged, "{outcome:?}");
        assert_eq!(
            guard.calls,
            if guard.rejected || guard.future || guard.future_end {
                1
            } else {
                2
            }
        );
        assert_eq!(slot_free(&lab.db()).is_ok(), guard.forged);
        let report = lab.read().experiment_evidence(&lab.home, false);
        assert!(!report.contains("Verified observations"), "{report}");

        let reason = match case {
            "forged" => "disagrees",
            "lost" => "LostDisposal",
            _ => "Rejected guard evidence",
        };

        assert!(report.contains(reason), "{report}");

        if guard.future || guard.future_end {
            assert!(report.contains("0/3 confirmed") && report.contains("possible charge"));
            assert!(!report.contains("execution observed"));
            let copy = proof::copy(&home);
            let saved = Review::load(copy.path(), lab.read().id()).unwrap();
            assert_eq!(saved.experiment_evidence(copy.path(), false), report);
            let raw = saved.experiment_evidence(copy.path(), true);
            assert!(raw.contains("\"rejected\":{\"sha256\":"));
            assert!(raw.contains(&format!("\"attempt\":\"{}-1\"", consent.id())));
            assert!(!raw.contains("\"progress\":{"));
        }
    }
}

#[test]
fn refused_before_send_spends_the_attempt_but_only_a_real_guard_owes_disposal() {
    use crate::experiment::planning;
    let (home, lock) = reviewed();
    let lab = &home.lab;

    for phase in [1, 2] {
        for cancel in [true, false] {
            let consent = grant(&home).unwrap();
            let job = claim_experiment(&lock, consent.clone()).unwrap();
            let id = consent.id().to_owned();
            assert_eq!(planning::kind(&id), "experiment");
            let busy = planning::experiment_busy(&job.draft, true);
            assert!(busy.contains(lab.read().draft()) && busy.contains("experiment evidence"));

            let pause = |i| {
                assert_eq!(i, phase);
                if cancel {
                    job.cancel().unwrap();
                } else {
                    job.clock().store(setup().total_ms, Ordering::SeqCst);
                }
            };

            let mut guard = Guard {
                id,
                clock: Some(job.clock()),
                advance: Some(&pause),
                refused: phase,
                ..Default::default()
            };
            job.execute(&Scans::default(), &mut guard).unwrap();
            assert_eq!(guard.calls, phase);
            assert_eq!(guard.closes, phase - 1);
            assert!(idle(&lab.db()).unwrap());
            assert!(claim_experiment(&lock, consent).is_err());
            let summary = lab.read().experiment_evidence(&lab.home, false);
            let last = summary.rsplit("SYNTHETIC · ").next().unwrap();
            assert!(last.contains("phase refused before dispatch"), "{last}");
            assert_eq!(last.contains("late receipt"), !cancel);
            assert!(last.contains(if cancel { "Cancelled" } else { "Expired" }));
            assert!(!last.contains("Verified observations") && !last.contains("HOLD"));
        }
    }
}

#[test]
fn refusal_before_guard_creation_spends_consent_without_disposal_or_retry() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let root = tempfile::tempdir().unwrap();

    for conflict in [true, false] {
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let path = root.path().join(consent.id());

        if conflict {
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("start.json"), "existing").unwrap();
        }

        let mut guard = Guard {
            id: consent.id().into(),
            blocked_dir: Some(&path),
            ..Default::default()
        };
        job.execute(&Scans::default(), &mut guard).unwrap();
        assert_eq!((guard.calls, guard.closes), (1, 0));
        let retained = std::fs::read_to_string(path.join("start.json")).unwrap();
        assert_eq!(retained, if conflict { "existing" } else { "partial" });
        experiment::recover(&mut lab.db()).unwrap();
        assert!(idle(&lab.db()).unwrap());
        assert!(claim_experiment(&lock, consent).is_err());
        let report = lab.read().experiment_evidence(&lab.home, false);
        let last = report.rsplit("SYNTHETIC · ").next().unwrap();
        assert!(last.contains("phase refused before dispatch") && last.contains("0/3 confirmed"));
        assert!(!last.contains("Lost") && !last.contains("HOLD"));
    }
}

#[test]
fn uncertain_guard_delivery_never_becomes_an_unstarted_phase() {
    let (home, lock) = reviewed();
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let mut guard = Guard {
        id: consent.id().into(),
        uncertain: true,
        ..Default::default()
    };
    assert!(job.execute(&Scans::default(), &mut guard).is_err());
    assert_eq!((guard.calls, guard.closes), (1, 1));
    assert!(experiment::recover(&mut home.lab.db()).is_err());
    let report = home.lab.read().experiment_evidence(&home.lab.home, false);
    assert!(report.contains("LostGuard") && report.contains("possible charge"));
    assert!(!report.contains("phase refused before dispatch"));
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(slot_free(&home.lab.db()).is_err());
}

#[test]
fn withdrawal_rejection_and_missing_disposal_survive_together() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();

    let retire = |i| {
        assert_eq!(i, 1);
        lab.decide(Choice::Withdraw);
    };

    let mut guard = Guard {
        id: consent.id().into(),
        clock: Some(job.clock()),
        advance: Some(&retire),
        rejected: true,
        lost: true,
        ..Default::default()
    };
    assert!(job.execute(&Scans::default(), &mut guard).is_err());
    assert_eq!((guard.calls, guard.closes), (1, 1));
    assert!(experiment::recover(&mut lab.db()).is_err());
    let copy = proof::copy(&home);
    let saved = Review::load(copy.path(), lab.read().id()).unwrap();
    let report = saved.experiment_evidence(copy.path(), false);

    for expected in [
        "Retired",
        "Rejected guard evidence",
        "LostDisposal",
        "HOLD",
        "2/3 confirmed",
    ] {
        assert!(report.contains(expected), "{expected} missing in {report}");
    }

    let raw = saved.experiment_evidence(copy.path(), true);

    for ending in ["-1\"", "-1x\""] {
        assert!(raw.contains(&format!("\"attempt\":\"{}{ending}", consent.id())));
    }

    assert!(raw.contains("\"rejected\":{\"sha256\":") && raw.contains("\"disposed\":false"));
    assert!(!report.contains("Verified observations"));
    assert!(slot_free(&lab.db()).is_err());
    assert!(lab.read().cancellable().is_none());

    // The last plausible checkpoint still needs an independent time bound
    // when the final reply was rejected and the attempt remains pending.
    reject_future_phase(
        &copy.path().join("drafts.sqlite3"),
        copy.path(),
        lab.read().id(),
        1000,
    );
}

pub(super) fn reject_future_phase(
    db: &std::path::Path,
    home: &std::path::Path,
    proposal: &str,
    since: u64,
) {
    let cold = replace_field(
        db,
        home,
        proposal,
        &format!("\"since_us\":{since},"),
        "\"since_us\":5000,",
    );
    assert!(
        cold.contains("inconsistent guard timing") && !cold.contains("Verified observations"),
        "{cold}"
    );
}

pub(super) fn replace_field(
    db: &std::path::Path,
    home: &std::path::Path,
    proposal: &str,
    original: &str,
    other: &str,
) -> String {
    let conn = rusqlite::Connection::open(db).unwrap();
    let body: Vec<u8> = conn
        .query_row(
            "SELECT body FROM experiment_events ORDER BY seq DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let text = String::from_utf8(body).unwrap();
    let changed = text.replacen(original, other, 1);
    assert_ne!(changed, text);
    let sha = digest(changed.as_bytes());
    conn.execute(
        "UPDATE experiment_events SET sha256=?,body=? WHERE seq=(SELECT seq FROM experiment_head)",
        (&sha, changed.as_bytes()),
    )
    .unwrap();
    conn.execute("UPDATE experiment_head SET sha256=?", [&sha])
        .unwrap();
    drop(conn);
    let saved = Review::load(home, proposal).unwrap();
    saved.verify_experiment(home, &sha)
}
