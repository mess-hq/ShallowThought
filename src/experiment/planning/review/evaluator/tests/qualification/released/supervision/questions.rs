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
            Err(_) => return Some(Err(invalid("simulated claim refused"))),
        };

        let release = lock.dir().join("release-comparison");
        let id = confirmed.id().to_owned();
        let run = Arc::clone(&job);
        Some(Ok(Self::simulated_experiment(id.clone(), job, move || {
            simulate(&release, &run, id);
        })))
    }
}

fn simulate(release: &Path, job: &experiment::Job, id: String) {
    let start = Instant::now();

    while !release.exists() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
    }

    let scans = Scans::default();
    let mut guard = Guard {
        clock: Some(job.clock()),
        id,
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

    let read = || {
        lab.read()
            .experiment_progress(&lab.db(), &lab.home)
            .unwrap()
    };

    assert!(matches!(read(), experiment::Progress::Qualifying));
    drop(job);
    drop(lock);
    assert!(matches!(read(), experiment::Progress::QualificationHold(id) if id == consent.id()));
    assert_eq!(home.counts(), (1, 18, 1));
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
