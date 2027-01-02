//! An unsettled call blocks the slot until a person accounts for it. That
//! record closes the request without inventing a result or a retry.

use std::os::unix::fs::DirBuilderExt;

use super::*;

fn settle(home: &Path, id: &str) -> Result<(), Error> {
    crate::experiment::planning::settle(&HomeLock::held(home), id)
}

fn unsettled(lab: &Lab) -> (Submission, Journal) {
    let job = lab.request();
    let mut writer = lab.admit(&job).unwrap();
    writer
        .record
        .begin(Role::Select, writer.record.accepted_ms)
        .unwrap();
    writer.save().unwrap();
    (job, writer)
}

#[test]
fn only_a_recorded_accounting_releases_an_unsettled_call() {
    let lab = Lab::new();
    let (mut job, mut writer) = unsettled(&lab);
    let id = job.inputs.id.clone();
    // An offline reader already shows the call as lost. Only the next
    // owner's reconciliation makes that durable and open to accounting.
    assert_eq!(lab.history().unwrap().unwrap().unsettled(), Some(&*id));
    questions::check_provider_successor(&lab.home, &id, &id);
    assert!(settle(&lab.home, &id).is_err());
    assert!(lab.reconcile().is_some());
    assert!(settle(&lab.home, &format!("proposal-{}", "0".repeat(32))).is_err());
    let refused = lab.admit(&lab.request()).err().unwrap().to_string();
    assert!(refused.contains(&lab.draft.id), "{refused}");

    settle(&lab.home, &id).unwrap();
    assert_eq!(lab.reconcile(), None);
    let saved = lab.history().unwrap().unwrap();
    assert_eq!(saved.record.stop, Some(record::Stop::Accounted));
    assert!(saved.record.outstanding() && !saved.record.held());
    assert!(saved.unsettled().is_none() && saved.cancellable().is_none());
    let view = saved.details(&lab.draft);

    for text in [
        "unsettled call accounted for",
        "Settlement, usage and observed model unknown",
        "Recorded attempts · 1",
    ] {
        assert!(view.contains(text), "{view}");
    }

    // Neither a repeat nor the original writer's late answer changes it.
    assert!(settle(&lab.home, &id).is_err());
    let call = writer.record.attempts[0].id.clone();
    let at = writer.record.accepted_ms + 1;
    writer
        .record
        .complete(&call, reply(CHOICE), 1, at, &mut job.excerpts)
        .unwrap();
    assert!(writer.save().is_err());
    assert_eq!(lab.history().unwrap().unwrap().sha256, saved.sha256);

    // The slot is free again, for a request with its own grant.
    let next = lab.request();
    assert_eq!(next.inputs.number, 2);
    lab.admit(&next).unwrap();
}

#[test]
fn a_copied_draft_database_keeps_the_hold_and_the_same_exit() {
    let lab = Lab::new();
    let (job, _writer) = unsettled(&lab);
    let hold = lab.reconcile();
    assert!(hold.is_some());
    let fresh = lab.home.parent().unwrap().join("fresh");
    fs::DirBuilder::new().mode(0o700).create(&fresh).unwrap();
    fs::copy(
        lab.home.join("drafts.sqlite3"),
        fresh.join("drafts.sqlite3"),
    )
    .unwrap();
    assert_eq!(reconcile(&HomeLock::held(&fresh)), hold);
    settle(&fresh, &job.inputs.id).unwrap();
    assert_eq!(reconcile(&HomeLock::held(&fresh)), None);
    let moved = History::load(&fresh, &lab.draft.id, None).unwrap().unwrap();
    assert_eq!(moved.record.stop, Some(record::Stop::Accounted));
    // The original home made no such record.
    assert_eq!(lab.reconcile(), hold);
}

#[test]
fn an_unreadable_held_request_still_names_its_draft() {
    let lab = Lab::new();
    let (job, _writer) = unsettled(&lab);
    let db = journal::open(&lab.home).unwrap();
    db.execute("UPDATE proposals SET body=x'00' WHERE held=1", [])
        .unwrap();
    let hold = lab.reconcile().unwrap();
    assert!(
        matches!(&hold, Hold::Unreadable { draft: Some(d), .. } if *d == lab.draft.id),
        "{hold}"
    );
    let text = hold.to_string();
    assert!(text.contains("damaged planning record"), "{text}");
    assert!(settle(&lab.home, &job.inputs.id).is_err());
    // Text that is not an ID from this program is never echoed.
    db.execute(
        "UPDATE proposals SET draft='\u{1b}[31mdraft' WHERE held=1",
        [],
    )
    .unwrap();
    assert!(matches!(
        lab.reconcile(),
        Some(Hold::Unreadable { draft: None, .. })
    ));
}
