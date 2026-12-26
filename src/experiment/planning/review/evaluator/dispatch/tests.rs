//! A pending login must see a sibling's lost cleanup even while the
//! SQLite writer is busy. Inject the collection error without any process.

use std::fs;

use serde_json::json;

use super::{
    super::{Preview, Stage, tests::checks::designed},
    *,
};
use crate::experiment::{
    definition::agents::Scope,
    planning::{self, review::tests::Lab},
};

fn pair(lab: &Lab, owner: &HomeLock) -> Job {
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
    settings.save(&mut db, Scope::Investigation).unwrap();
    let reviewer = serde_json::from_value(json!({
        "grant":"claude","operator":{"claude":{
            "executable":lab.home.join("offline"),"cli_version":"2.1.353","model":"claude-sonnet-4-6"
        }},"ceiling":12,"login":{"home":lab.home,"config":null}
    })).unwrap();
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

    for index in 0..2 {
        let mut state = job.lock().unwrap();
        assert!(
            job.pass(&mut state, index, |r, now| r.begin_at(index, now))
                .unwrap()
        );
    }

    job
}

fn wait_for(observed: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(3);

    while !observed() {
        assert!(Instant::now() < until, "owner did not reach the barrier");
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn writer_wait_alone_keeps_the_login_usable() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = pair(&lab, &owner);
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
    let job = pair(&lab, &owner);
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
