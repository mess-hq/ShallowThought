//! Bridge to the disposable cross-process CLI rehearsal. No installed
//! executable, real collector or execution environment is used here.

use std::{
    env,
    path::Path,
    time::{Duration, Instant},
};

use super::*;
use crate::experiment::{
    Error,
    planning::{Active, invalid},
    service::home_path,
};

impl experiment::Preview {
    pub(in crate::experiment::planning::review::evaluator) fn rehearsal(
        home: &Path,
        review: &Review,
    ) -> Option<Result<(Self, Signals)>> {
        let id = env::var("THO_TEST_SWEEP").ok()?;
        assert_eq!(id, review.id());
        let signals = Signals::default();
        let mut setup = setup();

        if env::var_os("THO_TEST_EXPIRED").is_some() {
            signals.ms.store(setup.total_ms, Ordering::SeqCst);
        }

        if env::var_os("THO_TEST_DRIFT").is_some() {
            setup.tree_sha256 = digest(b"other");
        }

        Some(Self::freeze(home, review, setup, &signals).map(|screen| (screen, signals)))
    }
}

impl Active {
    pub(in crate::experiment::planning) fn rehearse(
        lock: &Arc<HomeLock>,
        confirmed: &experiment::Confirmation,
        owner: &str,
    ) -> Option<std::result::Result<Self, Error>> {
        env::var_os("THO_TEST_SWEEP")?;
        // Release admission must reject this simulation. Replace only the
        // installation, collector and clock around the same atomic claim.
        let rejected = experiment::Job::admit(lock, confirmed.clone(), owner)
            .err()
            .unwrap();
        assert!(
            rejected
                .to_string()
                .contains("only an isolated qualification")
        );

        let mut observed = setup();

        if env::var_os("THO_TEST_OWNER_DRIFT").is_some() {
            observed.tree_sha256 = digest(b"changed after confirmation");
        }

        let job = match experiment::Job::claim(
            lock,
            confirmed.clone(),
            owner,
            observed,
            Signals::default(),
            |_| Ok(selection()),
        ) {
            Ok(job) => Arc::new(job),
            Err(Failure::Experiment("stale experiment preview")) => {
                return Some(Err(invalid("simulated claim refused")));
            }
            Err(error) => panic!("unexpected simulated refusal: {error}"),
        };

        let release = lock.dir().join("release-comparison");
        let id = confirmed.id().to_owned();
        let run = Arc::clone(&job);
        Some(Ok(Self::simulated_experiment(id.clone(), job, move || {
            simulate(&release, &run, id);
        })))
    }
}

pub(super) fn verified(lab: &Lab) -> Value {
    let db = lab.db();
    let query = "SELECT sha256 FROM experiment_head WHERE singleton=1 AND active IS NULL";
    let pin: String = db.query_row(query, [], |row| row.get(0)).unwrap();
    let result = lab.read().verified_result(&db, &pin).unwrap();
    serde_json::from_str(&result).unwrap()
}

fn simulate(release: &Path, job: &experiment::Job, id: String) {
    let start = Instant::now();

    while !release.exists() {
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(10));
    }

    // Distinguishable measurements catch a reader that substitutes the
    // latest comparison when asked for an older pin on this same plan.
    let adjusted = env::var_os("THO_TEST_SECOND_COMPARISON").is_some();

    let change = |_: usize, reply: &mut Value| {
        if adjusted && reply["observation"]["tool"] == "sweep" {
            reply["observation"]["user_us"] = json!(28);
        }
    };

    let scans = Scans {
        change: Some(&change),
        ..Default::default()
    };
    let mut guard = Guard {
        clock: Some(job.clock()),
        id,
        adjusted,
        ..Default::default()
    };
    job.execute(&scans, &mut guard).unwrap();
    assert_eq!((scans.calls.get(), guard.calls, guard.closes), (4, 2, 1));
}

#[test]
fn the_same_unsettled_qualification_needs_a_hold_after_owner_loss() {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    let consent = disclosed(&home).confirm();
    let job = claim(&home, &lock, &consent).unwrap();

    let active = check_blocked_status(&lab.home, &lab.proposal, "accepted");
    assert!(active["reason"].as_str().unwrap().contains("qualification"));
    lab.decide(Choice::Withdraw);
    drop(job);
    drop(lock);
    let report = check_blocked_status(&lab.home, &lab.proposal, "unresolved");
    assert_eq!(report["unsettled_id"], consent.id());
    assert_eq!(
        report["next"],
        format!("tho history {} checks", lab.proposal)
    );
    assert!(report["reason"].as_str().unwrap().contains("Do not retry"));
    assert_eq!(home.counts(), (1, 18, 1));
}

fn settled_comparison() -> (Home, Arc<HomeLock>, Value) {
    let (home, lock) = reviewed();
    let consent = grant(&home).unwrap();
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let mut guard = Guard {
        clock: Some(job.clock()),
        id: consent.id().into(),
        ..Default::default()
    };
    job.execute(&Scans::default(), &mut guard).unwrap();
    let lab = &home.lab;
    let receipt = check_blocked_status(&lab.home, &lab.proposal, "complete");
    assert_eq!(receipt["experiment_id"], consent.id());
    assert_eq!(receipt["synthetic"], true);
    assert_eq!(receipt["comparison"]["historical"], false);
    assert_eq!(
        receipt["comparison"]["qualification_id"],
        receipt["qualification_id"]
    );
    assert_eq!(receipt["action"]["kind"], "verify");
    assert!(receipt["evidence_sha256"].is_string());
    (home, lock, receipt)
}

fn check_retained(lab: &Lab, receipt: &Value, state: &str) -> Value {
    let report = check_blocked_status(&lab.home, &lab.proposal, state);

    for key in ["experiment_id", "evidence_sha256", "synthetic"] {
        assert_eq!(report[key], receipt[key], "{key}");
    }

    let pin = receipt["evidence_sha256"].as_str().unwrap();
    let evidence = lab.read().verify_experiment(&lab.home, pin);
    assert!(evidence.contains("Verified observations"), "{evidence}");
    let admissions: i64 = lab
        .db()
        .query_row(
            "SELECT count(*) FROM experiment_events WHERE id LIKE 'experiment-%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(admissions, 1);
    report
}

#[test]
fn requalification_preserves_the_settled_comparison_even_after_owner_loss() {
    let (home, lock, receipt) = settled_comparison();
    let lab = &home.lab;
    let consent = disclosed(&home).confirm();
    let job = claim(&home, &lock, &consent).unwrap();
    let active = check_retained(lab, &receipt, "accepted");
    assert!(active["reason"].as_str().unwrap().contains("qualification"));
    assert_eq!(active["qualification_id"], consent.id());
    assert_eq!(active["comparison"]["historical"], true);
    assert_eq!(active["action"]["kind"], "wait");
    drop(job);
    drop(lock);
    let held = check_retained(lab, &receipt, "unresolved");
    assert_eq!(held["unsettled_id"], consent.id());
    assert_eq!(held["next"], format!("tho history {} checks", lab.proposal));
    assert_eq!(home.counts(), (2, 36, 1));
}

#[test]
fn successful_requalification_requires_fresh_review_on_the_same_proposal() {
    let (home, lock, receipt) = settled_comparison();
    let lab = &home.lab;
    check_retained(lab, &receipt, "complete");
    let q2 = qualify(&home, &lock, false);
    assert!(grant(&home).is_err());
    let pending = check_retained(lab, &receipt, "evaluator_review_required");
    assert_eq!(pending["qualification_id"], q2);
    assert_eq!(pending["action"]["actor"], "human");
    assert_eq!(pending["comparison"]["historical"], true);
    assert_eq!(
        pending["comparison"]["qualification_id"],
        receipt["qualification_id"]
    );
    Inspection::open(&lab.home, &lab.read())
        .unwrap()
        .accept(&lab.home)
        .unwrap();
    let next = crate::experiment::planning::questions::check_status(
        &lab.home,
        &lab.proposal,
        "experiment_grant_required",
        true,
    );
    assert_eq!(next["experiment_id"], receipt["experiment_id"]);
    assert_eq!(next["evidence_sha256"], receipt["evidence_sha256"]);
    assert_eq!(next["action"]["kind"], "preview");
    assert_eq!(next["qualification_id"], q2);
    assert!(!lab.db().table_exists(None, "experiment_previews").unwrap());
    let consent = grant(&home).unwrap();
    assert_ne!(consent.id(), receipt["experiment_id"]);
    let job = claim_experiment(&lock, consent.clone()).unwrap();
    let mut guard = Guard {
        clock: Some(job.clock()),
        id: consent.id().into(),
        ..Default::default()
    };
    let scans = Scans::default();
    job.execute(&scans, &mut guard).unwrap();
    assert_eq!((scans.calls.get(), guard.calls, guard.closes), (4, 2, 1));
    assert!(claim_experiment(&lock, consent.clone()).is_err());
    drop(lock);
    let second = check_blocked_status(&lab.home, &lab.proposal, "complete");
    assert_eq!(second["experiment_id"], consent.id());
    assert_eq!(second["comparison"]["qualification_id"], q2);
    assert_eq!(second["comparison"]["historical"], false);
    assert_ne!(second["evidence_sha256"], receipt["evidence_sha256"]);
    for saved in [receipt, second] {
        let pin = saved["evidence_sha256"].as_str().unwrap();
        let report = lab.read().verify_experiment(&lab.home, pin);
        assert!(report.contains(saved["experiment_id"].as_str().unwrap()));
        assert!(report.contains("Verified observations"));
    }
}

#[test]
fn a_failed_requalification_or_withdrawal_never_falls_back_to_the_first_pass() {
    let (home, lock, receipt) = settled_comparison();
    let lab = &home.lab;
    let failed = qualify(&home, &lock, true);
    let report = check_retained(lab, &receipt, "evaluator_unavailable");
    assert_eq!(report["qualification_id"], failed);
    assert_eq!(report["reason_code"], "qualification_failed");
    assert_eq!(report["comparison"]["historical"], true);
    assert!(grant(&home).is_err());
    lab.decide(Choice::Withdraw);
    check_retained(lab, &receipt, "design_approval_required");
    lab.decide(Choice::Approve);
    check_retained(lab, &receipt, "evaluator_unavailable");
    assert!(grant(&home).is_err());
}

#[test]
fn a_later_review_call_preserves_the_comparison_but_controls_the_next_step() {
    let (home, lock, receipt) = settled_comparison();
    let lab = &home.lab;
    let call = lab.admit(lab.preview(Role::Ask, "Why?").unwrap()).unwrap();
    let active = check_retained(lab, &receipt, "accepted");
    assert_eq!(active["job_id"], call.id);
    assert_eq!(active["providers"]["held"]["remaining_calls"], 0);
    assert_eq!(active["action"]["kind"], "wait");
    assert_eq!(
        active["next"],
        format!("tho status {} --json", lab.proposal)
    );
    drop(lock);
    let held = check_retained(lab, &receipt, "unresolved");
    assert_eq!(held["unsettled_id"], call.id);
    assert_eq!(held["next"], format!("tho history {}", lab.draft));
    assert!(held["reason"].as_str().unwrap().contains("Do not retry"));

    // A damaged comparison cannot supply a digest or hide a separately
    // verified outstanding provider call.
    lab.db()
        .execute("UPDATE experiment_head SET sha256='damaged'", [])
        .unwrap();
    let damaged = check_blocked_status(&lab.home, &lab.proposal, "unresolved");
    assert_eq!(damaged["unsettled_id"], call.id);
    assert!(damaged["experiment_id"].is_null() && damaged["evidence_sha256"].is_null());
    let reason = damaged["reason"].as_str().unwrap();
    assert!(reason.contains("Cannot verify"));
    assert_eq!(damaged["history_problem"], "history_unverified");
}

#[test]
fn editing_the_draft_cannot_hide_a_lost_scan_on_either_side_of_recovery() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let consent = grant(&home).unwrap();
    claim_experiment(&lock, consent.clone())
        .unwrap()
        .drop_after_scan_intent();
    lab.edit_preference();
    drop(lock);
    check_lost_comparison(lab, consent.id());

    // A successor locks the home without owning the previous scan.
    let successor = Arc::new(HomeLock::held(&lab.home));
    assert!(experiment::recover(&mut lab.db()).is_err());
    check_lost_comparison(lab, consent.id());
    assert!(claim_experiment(&successor, consent).is_err());
    assert!(slot_free(&lab.db()).is_err());
}

pub(super) fn check_lost_comparison(lab: &Lab, id: &str) {
    let status = check_blocked_status(&lab.home, &lab.proposal, "unresolved");
    assert_eq!(status["experiment_id"], id);
    assert_eq!(status["synthetic"], true);
    assert!(status["evidence_sha256"].is_null());
    assert_eq!(
        status["next"],
        format!("tho history {} evidence", lab.proposal)
    );
    assert!(status["reason"].as_str().unwrap().contains("Do not retry"));
}

/// Independent scripted decisions, on the proposal and evaluator actually
/// produced by the TOML workflow. Never manufacture an approved parent.
#[test]
fn prepare() {
    let Ok(action) = env::var("THO_TEST_SWEEP_STEP") else {
        return;
    };
    let home = home_path().unwrap();
    let id = env::var("THO_TEST_SWEEP").unwrap();
    let review = Review::load(&home, &id).unwrap();
    let lock = Arc::new(HomeLock::held(&home));

    match action.as_str() {
        "qualify" => {
            let preview =
                Preview::prepare(&home, &review, policy_at(&home), &Signals::default()).unwrap();
            assert!(preview.inspection.contains(SOURCE));
            let consent = through_service(&preview.confirm());
            let job = Job::claim(
                &lock,
                &consent,
                &"a".repeat(32),
                policy_at(&home),
                Signals::default(),
            )
            .unwrap();
            let mut guard = Synthetic {
                claim: consent.id().into(),
                clock: Some(job.clock()),
                ..Default::default()
            };
            job.execute(&mut guard).unwrap();
            assert!(guard.closed);
            assert_eq!((guard.attempts.len(), guard.inputs.len()), (18, 17));
        }
        "accept" => {
            assert!(
                experiment::Preview::freeze(&home, &review, setup(), &Signals::default()).is_err()
            );
            let review = Inspection::open(&home, &review).unwrap();
            assert!(review.summary.contains(SOURCE) && review.summary.contains("17/17"));
            review.accept(&home).unwrap();
        }
        _ => panic!("unknown fixture step"),
    }
}
