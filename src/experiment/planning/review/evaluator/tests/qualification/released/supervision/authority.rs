//! Neither a preview nor the same program bytes can follow a new decision.

use super::*;

fn blocked_previews(home: &std::path::Path, review: &Review) -> [String; 2] {
    [
        experiment::Preview::open(home, review)
            .err()
            .expect("experiment blocked"),
        Preview::open(home, review)
            .err()
            .expect("qualification blocked"),
    ]
}

#[test]
fn a_comparison_settled_after_lookup_cannot_invite_another_preview() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let eligible = lab.read();
    let grant = grant(&home).unwrap();
    let job = claim_experiment(&lock, grant.clone()).unwrap();
    let mut guard = Guard {
        clock: Some(job.clock()),
        id: grant.id().into(),
        ..Default::default()
    };
    job.execute(&Scans::default(), &mut guard).unwrap();
    let before = lab.saved();
    let preview =
        experiment::Preview::freeze(&lab.home, &eligible, setup(), &home.signals).unwrap();
    assert!(experiment::choose(&lab.home, preview, None, &home.signals).is_err());
    assert!(!lab.db().table_exists(None, "experiment_previews").unwrap());
    assert_eq!(lab.saved(), before);
}

#[test]
fn a_competing_draft_can_identify_the_holder_without_a_grant() {
    let (earlier, first) = reviewed();
    let competing = earlier.lab.read();
    drop(first);
    let home = walkthrough_in(true, Some(earlier.lab));
    let lab = &home.lab;
    assert_ne!(competing.draft(), lab.draft);
    let lock = Arc::new(HomeLock::held(&lab.home));
    qualify(&home, &lock, false);
    Inspection::open(&lab.home, &lab.read())
        .unwrap()
        .accept(&lab.home)
        .unwrap();
    let consent = grant(&home).unwrap();
    let id = consent.id().to_owned();
    let job = claim_experiment(&lock, consent).unwrap();

    let blocked = |can_cancel| {
        let before = lab.saved();
        let [experiment, qualification] = blocked_previews(&lab.home, &competing);
        assert!(
            qualification.contains("No grant · 0 starts"),
            "{qualification}"
        );

        for message in [experiment, qualification] {
            assert!(message.contains(&lab.draft), "{message}");
            assert!(message.contains("experiment evidence"));
            assert_eq!(
                message.contains("Cancellation can still be requested"),
                can_cancel
            );
            assert_eq!(message.contains("compatible client"), can_cancel);
        }

        let status = check_blocked_status(&lab.home, competing.id(), "unresolved");
        assert_eq!(status["draft_id"], competing.draft());
        assert_eq!(status["blocking_draft_id"], lab.draft);
        assert_eq!(status["reason_code"], "slot_unavailable");
        assert_eq!(status["action"]["kind"], "reconcile");
        assert_eq!(status["action"]["actor"], "human");
        assert_eq!(status["action"]["target"], "draft");
        let reason = status["reason"].as_str().unwrap();
        assert!(reason.contains(&lab.draft));
        assert_eq!(
            reason.contains("Cancellation can still be requested"),
            can_cancel
        );
        let error = blocked_continuation(lab, competing.id());
        assert_eq!(error["reason_code"], "slot_unavailable");
        assert_eq!(error["blocking_draft_id"], lab.draft);
        assert_eq!(error["action"], status["action"]);
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(&lab.draft));
        assert_eq!(
            message.contains("Cancellation can still be requested"),
            can_cancel
        );
        assert_eq!(lab.saved(), before);
    };

    blocked(true);
    job.drop_after_scan_intent();
    drop(lock);
    blocked(false);
    crate::experiment::service::before_recovery(&lab.home, |_| {
        questions::check_lost_comparison(lab, &id);
        blocked(false);
    });
    let _successor = HomeLock::held(&lab.home);
    assert!(experiment::recover(&mut lab.db()).is_err());
    blocked(false);

    lab.db()
        .execute("UPDATE experiment_head SET sha256='damaged'", [])
        .unwrap();

    for message in blocked_previews(&lab.home, &competing) {
        assert!(
            !message.contains(&lab.draft)
                && !message.contains("Cancellation can still be requested")
        );
    }

    let error = blocked_continuation(lab, competing.id());
    assert_eq!(error["reason_code"], "history_unverified");
    assert!(error["blocking_draft_id"].is_null());
    assert!(!error.to_string().contains(&lab.draft));
}

pub(super) fn blocked_continuation(lab: &Lab, request: &str) -> Value {
    use std::os::unix::fs::MetadataExt;

    let listener = || {
        std::fs::symlink_metadata(lab.home.join("daemon.sock"))
            .ok()
            .map(|m| (m.dev(), m.ino()))
    };

    let listening = listener();
    let before = std::fs::read(lab.home.join("drafts.sqlite3")).unwrap();
    // Invoke the shared dispatcher in the library test executable so a
    // simulation can reach the same slot check as an isolated installation.
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "experiment::tests::interruptions::worker",
            "--nocapture",
        ])
        .env_clear()
        .env("PATH", "")
        .env("HOME", &lab.home)
        .env("THO_HOME", &lab.home)
        .env("THO_TEST_MODE", "cli")
        .env("THO_TEST_ARGS", format!("tho experiment {request} --json"))
        .current_dir(&lab.home)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(result.stdout, b"\nrunning 1 test\n");
    let error: Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(error["kind"], "error");
    assert_eq!(error["request_id"], request);
    assert_eq!(
        std::fs::read(lab.home.join("drafts.sqlite3")).unwrap(),
        before
    );
    assert!(!lab.db().table_exists(None, "experiment_previews").unwrap());
    assert_eq!(listener(), listening);
    error
}

#[test]
fn cancellation_stops_the_offer_while_the_worker_still_owes_disposal() {
    use crate::experiment::{planning::Active, service};
    use std::sync::mpsc;
    let (home, previous) = reviewed();
    let lab = &home.lab;
    drop(previous);
    // The service registry expects a canonical path, including on macOS.
    let lock = Arc::new(HomeLock::held(&lab.home.canonicalize().unwrap()));
    let consent = grant(&home).unwrap();
    let [before, after] = service::cancellation_hints(&lock, || {
        let (signal, paused) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let id = consent.id().to_owned();
        let job = Arc::new(claim_experiment(&lock, consent).unwrap());
        let worker = Active::simulated_experiment(id.clone(), Arc::clone(&job), move || {
            let pause = |phase| {
                assert_eq!(phase, 1);
                signal.send(()).unwrap();
                wait.recv().unwrap();
            };

            let mut guard = Guard {
                id,
                clock: Some(job.clock()),
                advance: Some(&pause),
                ..Default::default()
            };
            job.execute(&Scans::default(), &mut guard).unwrap();
            assert_eq!((guard.calls, guard.closes), (1, 1));
        });
        paused.recv().unwrap();
        (worker, resume)
    });

    for (messages, cancellable) in [(before, true), (after, false)] {
        for message in messages {
            assert!(message.contains(&lab.draft) && message.contains("experiment evidence"));
            assert_eq!(
                message.contains("Cancellation can still be requested"),
                cancellable,
                "{message}"
            );
            assert_eq!(message.contains("compatible client"), cancellable);
        }
    }

    assert!(slot_free(&lab.db()).is_ok());
}

#[test]
fn voluntary_review_is_available_and_also_invalidates_an_older_preview() {
    let home = walkthrough_with_review(false);
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    qualify(&home, &lock, false);
    let before = grant(&home).unwrap();
    let voluntary = Inspection::open(&lab.home, &lab.read()).unwrap();
    assert!(voluntary.summary.contains("Voluntary"));
    voluntary.accept(&lab.home).unwrap();
    assert!(claim_experiment(&lock, before).is_err());
    assert!(grant(&home).is_ok());
    let repeated = Inspection::open(&lab.home, &lab.read()).err().unwrap();
    assert!(repeated.starts_with("Already reviewed"));
}

#[test]
fn an_incomplete_or_failed_suite_has_no_route_to_a_human_acceptance() {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    assert!(Inspection::open(&lab.home, &lab.read()).is_err());
    qualify(&home, &lock, true);
    let before = lab.saved();
    assert!(Inspection::open(&lab.home, &lab.read()).is_err());
    assert!(grant(&home).is_err());
    assert_eq!(lab.saved(), before);
    assert_eq!(lab.version(), 8);
}

#[test]
fn inspecting_an_experiment_does_not_record_or_submit_it() {
    let (home, _lock) = reviewed();
    let lab = &home.lab;
    let saved = lab.saved();
    let preview =
        experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals).unwrap();
    assert!(preview.summary.contains("4 collector calls at most"));
    assert!(!preview.summary.contains("user-space-pairs-v2"));
    assert!(preview.details.contains("user-space-pairs-v2"));
    drop(preview);
    assert_eq!(lab.saved(), saved);

    // Even a fresh, explicit grant requires a separate owner handoff.
    let consent = grant(&home).unwrap();
    assert!(!consent.id().is_empty());
    assert_eq!(lab.saved(), saved);
}

#[test]
fn repeated_qualification_and_reapproval_invalidate_displayed_review() {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    qualify(&home, &lock, false);
    let open = || Inspection::open(&lab.home, &lab.read()).unwrap();
    let first = open();
    qualify(&home, &lock, false);
    assert!(first.accept(&lab.home).is_err());
    let (latest, stale) = (open(), open());
    latest.accept(&lab.home).unwrap();
    assert!(stale.accept(&lab.home).is_err());
    let sealed = grant(&home).unwrap();
    qualify(&home, &lock, false);
    assert!(grant(&home).is_err());
    assert!(claim_experiment(&lock, sealed).is_err());
    let pending = open();
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    assert!(pending.accept(&lab.home).is_err());
    assert!(
        lab.read()
            .experiment_evidence(&lab.home, false)
            .contains("Historical")
    );
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn changed_setup_clock_boundary_or_rehashed_claim_cannot_open_the_slot() {
    let (home, lock) = reviewed();
    let consent = grant(&home).unwrap();
    let before = home.lab.saved();
    let mut different = setup();
    different.workers += 1;

    let claim = |image, signals, installed| {
        experiment::Job::claim(&lock, consent.clone(), "owner", image, signals, installed)
    };

    assert!(claim(different, Signals::default(), |_| Ok(selection())).is_err());
    let late = Signals::default();
    late.ms.store(setup().total_ms, Ordering::SeqCst);
    assert!(claim(setup(), late, |_| Ok(selection())).is_err());
    assert!(claim(setup(), Signals::default(), |_| Err("missing")).is_err());
    let mut changed = json!(consent);
    changed["terms"]["reviewed"] = Value::Null;
    let mut altered: experiment::Confirmation = serde_json::from_value(changed).unwrap();
    altered.rehash();
    assert!(claim_experiment(&lock, altered).is_err());
    assert!(experiment::Job::admit(&lock, consent.clone(), "owner").is_err());
    assert_eq!(home.lab.saved(), before);
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    assert!(claim_experiment(&lock, consent.clone()).is_err());
    job.cancel().unwrap();
    let scans = Scans::default();
    job.execute(&scans, &mut Guard::default()).unwrap();
    assert_eq!(scans.calls.get(), 0);
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(idle(&home.lab.db()).unwrap());

    // A disappearing collector is not a crash, and has no pending intent.
    let next = grant(&home).unwrap();
    let job = claim_experiment(&lock, next.clone()).unwrap();
    job.run().unwrap();
    let summary = home.lab.read().experiment_evidence(&home.lab.home, false);
    assert!(summary.contains("CollectorUnavailable"));
    assert!(!summary.contains("OwnerLost"));
    assert!(claim_experiment(&lock, next).is_err());
    assert!(idle(&home.lab.db()).unwrap());
}

#[test]
fn reservation_loss_and_owner_loss_never_restore_a_spent_confirmation() {
    let (home, lock) = reviewed();
    let original = grant(&home).unwrap();
    let competitor = grant(&home).unwrap();
    drop(claim_experiment(&lock, original.clone()).unwrap());
    let lab = &home.lab;
    let mut db = lab.db();
    experiment::recover(&mut db).unwrap();
    assert!(idle(&db).unwrap());

    for consent in [original, competitor] {
        assert!(claim_experiment(&lock, consent).is_err());
    }

    assert!(
        lab.read()
            .experiment_evidence(&lab.home, false)
            .contains("OwnerLost")
    );
    assert!(grant(&home).is_ok());
    db.execute("DELETE FROM experiment_events WHERE seq=2", [])
        .unwrap();
    assert!(slot_free(&db).is_err());
    assert!(grant(&home).is_err());
    assert!(experiment::recover(&mut db).is_err());
}

#[test]
fn removing_the_original_bundle_blocks_admission_and_cold_replay() {
    let (home, lock) = reviewed();
    let consent = grant(&home).unwrap();
    let lab = &home.lab;
    lab.db()
        .execute("UPDATE simulations SET bundle=NULL", [])
        .unwrap();
    assert!(claim_experiment(&lock, consent).is_err());
    assert!(slot_free(&lab.db()).is_err());
    let report = lab.read().experiment_evidence(&lab.home, false);
    assert!(!report.contains("Human review accepted"));
    assert!(!report.contains("Verified observations"));
}
