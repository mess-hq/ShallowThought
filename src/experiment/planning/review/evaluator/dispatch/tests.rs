//! Unsent work must see a sibling's lost cleanup even while the SQLite
//! writer is busy or the worker is staging its input.

mod staging;

use std::fs;

use serde_json::json;

use super::{
    super::{Preview, Stage, tests::checks::designed},
    *,
};
use crate::experiment::{
    definition::agents::{Role, Scope},
    investigation::research::FailureKind,
    planning::{
        self,
        review::{attempt::Exposure, tests::Lab},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Direct,
    AfterLogin,
}

fn pair(lab: &Lab, owner: &HomeLock, delivery: Delivery) -> Job {
    let job = begin_first(lab, owner, delivery);

    if delivery == Delivery::AfterLogin {
        let mut state = job.lock().unwrap();
        assert!(
            job.pass(&mut state, 1, |r, now| r.begin_at(1, now))
                .unwrap()
        );
    }

    job
}

fn begin_first(lab: &Lab, owner: &HomeLock, delivery: Delivery) -> Job {
    let path = lab.home.join("environment.toml");
    let mut operator = fs::read_to_string(&path).unwrap();
    operator.push_str(
        r#"
[providers.claude]
executable = "offline"
cli_version = "2.1.353"
[agents.checks]
provider = "claude"
model = "claude-sonnet-4-6"
[pools.research]
agents = ["codex", "checks"]
max_parallel = 2
[roles]
planner = "codex"
methodology_reviewer = "checks"
research_pool = "research"
"#,
    );
    fs::write(path, operator).unwrap();
    let mut db = lab.db();
    let mut settings = DraftSettings::load(&lab.home, &db, &lab.draft).unwrap();
    settings.preferences.restore();

    let reviewer = match delivery {
        Delivery::Direct => {
            settings.preferences.choose(Role::Reviewer, Some("codex".into())).unwrap();
            lab.launch()
        }
        Delivery::AfterLogin => serde_json::from_value(json!({
            "grant":"claude","operator":{"claude":{
                "executable":lab.home.join("offline"),"cli_version":"2.1.353","model":"claude-sonnet-4-6"
            }},"ceiling":12,"login":{"home":lab.home,"config":null}
        })).unwrap(),
    };

    settings.save(&mut db, Scope::Investigation).unwrap();
    let launches = Launches {
        primary: lab.launch(),
        reviewer: Some(reviewer),
    };
    let preview = Preview::freeze_checks(
        &lab.read(),
        &lab.home,
        Stage::Both,
        launches,
        lab.home.clone().into(),
    )
    .unwrap();
    let job = Job::admit(
        owner,
        preview.grant().unwrap(),
        "owner",
        "build",
        Instant::now(),
    )
    .unwrap();
    assert!(job.parallel);

    let mut state = job.lock().unwrap();
    assert!(
        job.pass(&mut state, 0, |r, now| r.begin_at(0, now))
            .unwrap()
    );
    drop(state);
    job
}

fn wait_for(observed: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(3);

    while !observed() {
        assert!(Instant::now() < until, "owner did not reach the barrier");
        thread::yield_now();
    }
}

#[test]
fn writer_wait_alone_keeps_the_login_usable() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = pair(&lab, &owner, Delivery::AfterLogin);
    let db = lab.db();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::scope(|scope| {
        let control = scope.spawn(|| job.send(1).is_ok());
        wait_for(|| job.state.try_lock().is_err());
        db.execute_batch("COMMIT").unwrap();
        assert!(control.join().unwrap());
    });
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert!(record.second().unwrap().sent_ms.is_some());
}

#[test]
fn cleanup_loss_during_a_writer_wait_blocks_the_pending_login() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = pair(&lab, &owner, Delivery::AfterLogin);
    let db = lab.db();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    thread::scope(|scope| {
        // The control login finished. Its gate holds the mutex while our
        // transaction prevents it from recording a possible delivery.
        let control = scope.spawn(|| job.send(1).is_ok());
        wait_for(|| job.state.try_lock().is_err());
        let first = scope.spawn(|| job.settle(0, Instant::now(), Err(invalid("cleanup unknown"))));
        wait_for(|| job.uncertain.load(Ordering::Acquire));
        db.execute_batch("COMMIT").unwrap();
        assert!(
            !control.join().unwrap(),
            "the control prompt would have left"
        );
        assert!(first.join().unwrap().is_err());
    });
    assert!(planning::reconcile(&owner).is_some());
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert_eq!(record.stop, Some(Stop::Uncertain));
    assert!(record.held());
    assert!(record.attempt.as_ref().unwrap().completion.is_none());
    assert!(record.second().unwrap().sent_ms.is_none());
    assert!(review.checks_action(false).is_err());
    planning::settle(&owner, &record.inputs.id).unwrap();
    assert!(planning::idle(&db).unwrap());
}

// Isolate the two post-commit checks. The staging tests also drive
// the worker all the way through launch and collection.
fn handoff(job: &Job, delivery: Delivery) -> Result<(), Status> {
    match delivery {
        Delivery::AfterLogin => job.send(1).map(drop),
        Delivery::Direct => {
            let mut state = job.lock().unwrap();
            assert!(
                job.pass(&mut state, 1, |r, now| r.begin_at(1, now))
                    .unwrap()
            );
            job.workspace(job.launch.reviewer().unwrap(), job.requests[1].schema)
                .map(drop)
        }
    }
}

fn release(job: &Job, lose_peer: bool, resume: impl FnOnce()) {
    thread::scope(|scope| {
        let first = lose_peer.then(|| {
            let failed =
                scope.spawn(|| job.settle(0, Instant::now(), Err(invalid("cleanup unknown"))));
            // Joining now would wait on the mutex still held by the worker.
            wait_for(|| job.uncertain.load(Ordering::Acquire));
            failed
        });
        assert!(!job.cancel.load(Ordering::Acquire));
        assert!(Instant::now() < job.deadline);
        resume();

        if let Some(first) = first {
            assert!(first.join().unwrap().is_err());
        }
    });
}

fn release_commit(job: &Job, reader: &Connection, observer: &Connection, lose_peer: bool) {
    // Our read permits BEGIN IMMEDIATE. New readers are locked out
    // only once the writer needs an exclusive lock to finish.
    observer.busy_timeout(Duration::ZERO).unwrap();
    wait_for(|| {
        observer
            .query_row("SELECT id FROM preparations LIMIT 1", [], |_| Ok(()))
            .is_err_and(|e| e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy))
    });
    release(job, lose_peer, || reader.execute_batch("COMMIT").unwrap());
}

fn commit_wait(delivery: Delivery, lose_peer: bool) {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = pair(&lab, &owner, delivery);
    let reader = lab.db();
    let observer = lab.db();
    reader
        .execute_batch("BEGIN; SELECT id FROM preparations;")
        .unwrap();
    let started = Instant::now();
    let result = thread::scope(|scope| {
        let control = scope.spawn(|| handoff(&job, delivery));
        release_commit(&job, &reader, &observer, lose_peer);
        control.join().unwrap()
    });
    let saved = lab.read();
    let record = saved.preparation(None).unwrap();
    assert!(record.second().unwrap().sent_ms.is_some());

    if !lose_peer {
        assert_eq!(result, Ok(()));
        return;
    }

    assert_eq!(
        result,
        Err(Status::Cancelled),
        "the control prompt would have left"
    );
    // Collect the real gate failure. Only the successful login preceding
    // the second gate is simulated here.
    let launch = job.launch.reviewer().unwrap();
    let mut reply = ReadOnlyReply::collect(Err(result.unwrap_err()), "offline", launch, || {
        Err::<(), _>(Status::Cancelled)
    })
    .unwrap();
    reply.preflight_confirmed = (delivery == Delivery::AfterLogin).then_some(true);
    assert!(matches!(reply.message, Err(FailureKind::Launch)));
    job.settle(1, started, Ok(reply)).unwrap();
    assert!(planning::reconcile(&owner).is_some());
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert_eq!(record.stop, Some(Stop::Uncertain));
    assert!(record.held());
    assert!(record.attempt.as_ref().unwrap().completion.is_none());
    assert!(record.second().unwrap().completion.is_some());
    let receipts = &record.products.as_ref().unwrap().receipts;
    assert!(receipts[0].is_none() && receipts[1].is_some());
    assert_eq!(Exposure::of(record.second()), Exposure::Unsent);
    assert!(review.checks_action(false).is_err());
    planning::settle(&owner, &record.inputs.id).unwrap();
    assert!(planning::idle(&reader).unwrap());
}

#[test]
fn a_commit_wait_alone_permits_both_kinds_of_delivery() {
    commit_wait(Delivery::Direct, false);
    commit_wait(Delivery::AfterLogin, false);
}

#[test]
fn cleanup_loss_during_commit_withholds_a_direct_prompt() {
    commit_wait(Delivery::Direct, true);
}

#[test]
fn cleanup_loss_during_commit_withholds_a_prompt_after_login() {
    commit_wait(Delivery::AfterLogin, true);
}
