//! Drive the control author through the provider, process and
//! receipt paths. Only the evaluator's collection result is injected.

use std::sync::mpsc::{Receiver, Sender, channel};

use super::*;
use crate::experiment::{
    planning::review::evaluator::{
        Part,
        contract::Validation,
        tests::{checks::cases, draft, reply},
    },
    tests::double,
};

const LIMIT: Duration = Duration::from_secs(5);

// PATH is the disposable home alone. The shell uses only builtins. Count
// starts before reading. A prompt is compact JSON with no final newline.
const DOUBLE: &str = r#"#!/bin/sh
set -eu
if [ "$1" = "--restricted" ]; then
    printf x >> "$PATH/checks"
    if IFS= read -r prompt || [ -n "$prompt" ]; then exit 2; fi
    printf '%s\n' '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max"}'
    exit 0
fi
printf x >> "$PATH/starts"
if IFS= read -r prompt; then exit 2; fi
printf '%s' "$prompt" >> "$PATH/input"
if [ -f "$PATH/hold" ]; then
    : > "$PATH/received"
    while [ ! -f "$PATH/release" ]; do :; done
fi
while IFS= read -r event; do printf '%s\n' "$event"; done < "$PATH/reply"
"#;

fn install(lab: &Lab) {
    // Its first start must not count against a barrier or the job's deadline.
    double(&lab.home.join("offline"), DOUBLE);

    for name in ["checks", "starts", "input"] {
        fs::write(lab.home.join(name), []).unwrap();
    }
}

fn offline(lab: &Lab, owner: &HomeLock, delivery: Delivery) -> Job {
    install(lab);
    let job = begin_first(lab, owner, delivery);
    let answer = json!({"version":1, "answer":cases(&job.requests[1])});

    let events = match delivery {
        Delivery::Direct => vec![
            json!({"type":"thread.started","thread_id":"offline"}),
            json!({"type":"turn.started"}),
            json!({"type":"item.completed","item":{
                "id":"one","type":"agent_message","text":answer.to_string()
            }}),
            json!({"type":"turn.completed","usage":{"input_tokens":11,"output_tokens":7}}),
        ],
        Delivery::AfterLogin => vec![json!({
            "type":"result","subtype":"success","is_error":false,"num_turns":1,
            "model":"claude-sonnet-4-6","structured_output":answer
        })],
    };

    let response: String = events.iter().map(|event| format!("{event}\n")).collect();
    fs::write(lab.home.join("reply"), response).unwrap();
    job
}

fn captures(lab: &Lab) -> [Vec<u8>; 3] {
    ["checks", "starts", "input"].map(|name| fs::read(lab.home.join(name)).unwrap())
}

fn check_delivery(lab: &Lab, job: &Job, sent: bool) {
    let [checks, starts, input] = captures(lab);
    let approved = serde_json::to_vec(&job.requests[1]).unwrap();
    let review = lab.read();
    let inputs = &review.preparation(None).unwrap().inputs;
    let second = inputs.generated.as_ref().unwrap().second.as_ref().unwrap();
    assert_eq!(planning::digest(&approved), second.stdin_sha256);
    eprintln!(
        "control author · login checks={} starts={} bytes={} approved={}",
        checks.len(),
        starts.len(),
        input.len(),
        approved.len()
    );
    assert_eq!(
        (starts.len(), input.len()),
        (usize::from(sent), if sent { approved.len() } else { 0 })
    );

    if sent {
        assert_eq!(input, approved);
    }
}

fn pause_after_rewind(job: &Job) -> (Receiver<()>, Sender<()>) {
    let (arrive, ready) = channel();
    let (resume, release) = channel();
    job.lock().unwrap().after_rewind = Some(Box::new(move || {
        arrive.send(()).unwrap();
        release.recv_timeout(LIMIT).unwrap();
    }));
    (ready, resume)
}

fn staged(lab: &Lab, job: &Job, lose_peer: bool) -> Result<(), Error> {
    let (ready, resume) = pause_after_rewind(job);
    thread::scope(|scope| {
        let control = scope.spawn(|| job.work());
        ready.recv_timeout(LIMIT).unwrap();
        assert!(job.state.try_lock().is_err());
        let review = lab.read();
        let record = review.preparation(None).unwrap();
        assert!(record.second().unwrap().sent_ms.is_some());
        check_delivery(lab, job, false);
        release(job, lose_peer, || resume.send(()).unwrap());
        let result = control.join().unwrap();
        assert!(fs::read(lab.home.join("checks")).unwrap().is_empty());
        result
    })
}

fn withheld(record: &Record) {
    let done = record.second().unwrap().completion.as_ref().unwrap();
    assert_eq!(done.status, Status::Cancelled);
    assert!(matches!(done.message, Err(FailureKind::Launch)));
    assert_eq!(Exposure::of(record.second()), Exposure::Unsent);
    assert!(record.products.as_ref().unwrap().receipts[1].is_some());
}

fn delivered(record: &Record) {
    let control = record.second().unwrap();
    let done = control.completion.as_ref().unwrap();
    assert_eq!(done.status, Status::Exit(0));
    assert_eq!(done.validation, Validation::Controls);
    assert!(record.proposed().is_some() && !control.late);
    assert_eq!(Exposure::of(Some(control)), Exposure::Possible);
    assert!(record.products.as_ref().unwrap().receipts[1].is_some());
}

// Compare the entire record across owner changes, including the two
// assignments and receipt digests. Only explicit accounting frees the slot.
fn recover(lab: &Lab, job: Job, owner: HomeLock) {
    let captured = captures(lab);
    let mut expected = job.lock().unwrap().journal.record.clone();
    drop(job);
    drop(owner);
    assert!(expected.attempt.as_ref().unwrap().completion.is_none());
    assert!(expected.products.as_ref().unwrap().receipts[0].is_none());
    assert_eq!(expected.exposure(), Exposure::Possible);
    assert!(expected.second().unwrap().sent_ms.is_some());
    assert!(expected.next().is_none());
    let id = &expected.inputs.id;
    expected.stop = Some(Stop::Uncertain);

    for _ in 0..2 {
        let successor = HomeLock::held(&lab.home);
        assert_eq!(
            planning::reconcile(&successor),
            Some(planning::Hold::Unsettled {
                draft: lab.draft.clone(),
                proposal: id.clone(),
            })
        );
        assert!(!planning::idle(&lab.db()).unwrap());
        drop(successor);
        let review = lab.read();
        let reopened = review.preparation(None).unwrap();
        assert_eq!(
            planning::hash(reopened).unwrap(),
            planning::hash(&expected).unwrap()
        );
        assert!(reopened.held());
        assert_eq!(review.unsettled(), Some(id.as_str()));
        assert!(review.checks_action(false).is_err());
        assert!(review.checks_action(true).is_err());
        assert!(review.check_prepare().is_err());
        let status = review.evaluator(None, Part::Checks);
        assert!(status.contains("Outstanding processes and costs must be accounted for"));
        assert!(status.contains("Billed amount unknown"));
        assert!(captures(lab) == captured);
    }

    let successor = HomeLock::held(&lab.home);
    planning::settle(&successor, id).unwrap();
    assert!(planning::settle(&successor, id).is_err());
    assert_eq!(planning::reconcile(&successor), None);
    assert!(planning::idle(&lab.db()).unwrap());
    expected.stop = Some(Stop::Accounted);
    let review = lab.read();
    let accounted = review.preparation(None).unwrap();
    assert_eq!(
        planning::hash(accounted).unwrap(),
        planning::hash(&expected).unwrap()
    );
    assert!(captures(lab) == captured);
}

#[test]
fn withdrawal_after_staging_an_independent_review_prevents_launch() {
    use crate::experiment::planning::review::{
        Choice,
        evaluator::tests::checks::independent::{preview_review, ready},
    };

    let lab = ready();
    install(&lab);
    let owner = HomeLock::held(&lab.home);
    let job = Job::admit(
        &owner,
        preview_review(&lab).grant().unwrap(),
        "owner",
        "build",
        Instant::now(),
    )
    .unwrap();
    let (staged, resume) = pause_after_rewind(&job);
    thread::scope(|scope| {
        let reviewer = scope.spawn(|| job.run());
        staged.recv_timeout(LIMIT).unwrap();
        assert_eq!(
            lab.read().preparation(None).unwrap().exposure(),
            Exposure::Possible
        );
        lab.decide(Choice::Withdraw);
        resume.send(()).unwrap();
        reviewer.join().unwrap().unwrap();
    });

    assert!(captures(&lab).iter().all(Vec::is_empty));
    let review = lab.read();
    let saved = review.preparation(None).unwrap();
    assert_eq!(saved.exposure(), Exposure::Unsent);
    assert!(saved.products.as_ref().unwrap().receipts[0].is_some());
    assert!(saved.retired.is_some() && saved.admitted_review().is_none());
    let status = review.evaluator(None, Part::Checks);
    assert!(
        status.contains("3 authoring calls · no review calls"),
        "{status}"
    );
    assert!(planning::idle(&lab.db()).unwrap());
}

#[test]
fn cleanup_loss_after_rewind_withholds_a_direct_prompt() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = offline(&lab, &owner, Delivery::Direct);
    staged(&lab, &job, true).unwrap();
    check_delivery(&lab, &job, false);
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    withheld(record);
    let status = review.evaluator(None, Part::Checks);
    assert!(status.contains("no prompt sent"));
    assert!(status.contains("2 authoring calls · 0 builds · 0 trials"));
    recover(&lab, job, owner);
}

#[test]
fn healthy_cleanup_after_rewind_sends_exactly_one_approved_prompt() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = offline(&lab, &owner, Delivery::Direct);
    staged(&lab, &job, false).unwrap();
    job.settle(0, Instant::now(), Ok(reply(&draft()))).unwrap();
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    delivered(record);
    assert!(record.draft.is_some() && record.stop.is_none());
    assert!(record.products.as_ref().unwrap().receipts[0].is_some());
    assert_eq!(planning::reconcile(&owner), None);
    assert!(planning::idle(&lab.db()).unwrap());
    check_delivery(&lab, &job, true);
}

#[test]
fn a_lost_launch_failure_receipt_keeps_the_possible_charge() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = offline(&lab, &owner, Delivery::Direct);
    let db = lab.db();
    db.execute_batch(
        "CREATE TRIGGER reject_receipt BEFORE UPDATE ON preparations
         WHEN json_extract(CAST(NEW.body AS TEXT), '$.products.receipts[1]') IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'offline receipt failure'); END;",
    )
    .unwrap();
    let error = staged(&lab, &job, true).unwrap_err();
    check_delivery(&lab, &job, false);
    assert!(
        error.to_string().contains("offline receipt failure"),
        "{error}"
    );
    db.execute_batch("DROP TRIGGER reject_receipt").unwrap();
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert!(record.second().unwrap().completion.is_none());
    assert!(record.products.as_ref().unwrap().receipts[1].is_none());
    assert_eq!(Exposure::of(record.second()), Exposure::Possible);
    let status = review.evaluator(None, Part::Checks);
    assert!(status.contains("3 authoring calls · 0 builds · 0 trials"));
    assert!(!status.contains("no prompt sent"));
    recover(&lab, job, owner);
}

#[test]
fn cleanup_loss_after_delivery_preserves_the_control_authors_reply() {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = offline(&lab, &owner, Delivery::Direct);
    fs::write(lab.home.join("hold"), []).unwrap();
    thread::scope(|scope| {
        let control = scope.spawn(|| job.work());
        wait_for(|| lab.home.join("received").exists());
        check_delivery(&lab, &job, true);
        assert!(
            job.settle(0, Instant::now(), Err(invalid("cleanup unknown")))
                .is_err()
        );
        assert!(!job.cancel.load(Ordering::Acquire));
        fs::write(lab.home.join("release"), []).unwrap();
        control.join().unwrap().unwrap();
    });
    delivered(lab.read().preparation(None).unwrap());
    check_delivery(&lab, &job, true);
    recover(&lab, job, owner);
}

fn delayed_commit(delivery: Delivery, lose_peer: bool) {
    let lab = designed();
    let owner = HomeLock::held(&lab.home);
    let job = offline(&lab, &owner, delivery);
    let reader = lab.db();
    let observer = lab.db();

    let block = || {
        reader
            .execute_batch("BEGIN; SELECT id FROM preparations;")
            .unwrap()
    };

    // A checked command has a separate prompt-free intent. Let that
    // commit first, then hold the transaction that records delivery.
    let pause = (delivery == Delivery::AfterLogin).then(|| pause_after_rewind(&job));

    if pause.is_none() {
        block();
    }

    thread::scope(|scope| {
        let control = scope.spawn(|| job.work());

        if let Some((ready, resume)) = pause {
            ready.recv_timeout(LIMIT).unwrap();
            block();
            resume.send(()).unwrap();
        }

        release_commit(&job, &reader, &observer, lose_peer);
        control.join().unwrap().unwrap();
    });
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    let attempt = record.second().unwrap();
    assert!(attempt.sent_ms.is_some());
    let checked = delivery == Delivery::AfterLogin;
    assert_eq!(
        fs::read(lab.home.join("checks")).unwrap().len(),
        usize::from(checked)
    );
    assert_eq!(
        attempt.completion.as_ref().unwrap().preflight_confirmed,
        checked.then_some(true)
    );
    check_delivery(&lab, &job, !lose_peer);

    if lose_peer {
        withheld(record);
        recover(&lab, job, owner);
    } else {
        delivered(record);
        job.settle(0, Instant::now(), Ok(reply(&draft()))).unwrap();
        assert!(planning::idle(&lab.db()).unwrap());
    }
}

#[test]
fn delayed_delivery_commits_gate_the_actual_provider_commands() {
    for delivery in [Delivery::Direct, Delivery::AfterLogin] {
        delayed_commit(delivery, true);
        delayed_commit(delivery, false);
    }
}
