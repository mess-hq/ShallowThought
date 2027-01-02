use std::fs;
use std::sync::atomic::AtomicBool;

use super::{Desktop, Error, Phase, Request, SetupNeed};
use crate::experiment::{
    planning::review::Standing,
    session::{Brief, Origin, drafts::Local},
};

fn open(root: &tempfile::TempDir) -> Desktop {
    Desktop::at(root.path().join("state")).unwrap()
}

#[test]
fn opening_is_read_only_and_an_unconfigured_draft_round_trips_exactly() {
    let root = tempfile::tempdir().unwrap();
    let mut d = open(&root);
    assert_eq!(d.text(), "");
    assert!(matches!(
        d.request(),
        Ok(Request::Setup(SetupNeed::FirstAgent))
    ));
    assert!(matches!(d.preview(), Err(Error::EnvironmentRequired)));
    d.edit("").unwrap();
    assert!(!d.home.exists());

    let question = "  What about 25 µs?\nΔ時間 🧪  \n";
    d.edit(question).unwrap();
    let saved = d.cursor.as_ref().unwrap().draft().unwrap();
    assert_eq!(saved.brief.question(), question.trim());
    assert_eq!(saved.directory, None);
    assert_eq!(saved.directory_id, None);
    assert_eq!(saved.brief.context(), None);
    assert_eq!(saved.origin, Origin::Typed);
    assert_eq!(open(&root).text(), question);
    assert!(matches!(d.preview(), Err(Error::EnvironmentRequired)));
    assert!(d.drafts.greeting().unwrap().is_none());

    d.edit("").unwrap();
    let mut cleared = open(&root);
    assert_eq!(cleared.text(), "");
    assert!(cleared.reading().is_none());
    assert!(cleared.start("", &AtomicBool::new(false)).is_err());
    cleared.edit("Replaced").unwrap();
    assert_eq!(open(&root).text(), "Replaced");
}

#[test]
fn neither_an_existing_cli_draft_nor_a_competing_window_is_an_autosave_target() {
    let root = tempfile::tempdir().unwrap();
    let mut a = open(&root);
    let local = Local {
        directory: Some(root.path()),
        greeting: "welcome",
    };
    let other = a
        .drafts
        .create_with(
            &Brief::new("Existing project?", Some("With context"), true).unwrap(),
            &Origin::Typed,
            &local,
            None,
        )
        .unwrap();
    let mut b = open(&root);
    assert!(b.text().is_empty());
    a.edit("First").unwrap();
    assert!(matches!(b.edit("Second"), Err(Error::DraftConflict)));
    assert!(matches!(b.request(), Err(Error::Invalid(_))));
    assert!(b.preview().is_err());

    let mut b = open(&root);
    a.edit("Newer").unwrap();
    assert!(matches!(b.request(), Err(Error::DraftConflict)));
    assert!(matches!(b.edit("Stale"), Err(Error::DraftConflict)));
    assert_eq!(open(&root).text(), "Newer");
    let draft = a.cursor.as_ref().unwrap().draft().unwrap();
    a.drafts
        .save(
            draft,
            &Brief::new("Edited in terminal", None, false).unwrap(),
            &Standing::Absent,
            &local,
        )
        .unwrap()
        .unwrap();
    assert!(matches!(a.edit("Old"), Err(Error::DraftConflict)));
    assert_eq!(open(&root).text(), "Edited in terminal");
    assert_eq!(a.drafts.load(&other.id).unwrap(), other);
    assert_eq!(a.drafts.greeting().unwrap().as_deref(), Some("welcome"));
}

#[test]
fn a_write_failure_or_invalid_edit_withdraws_the_offer_until_saved() {
    let root = tempfile::tempdir().unwrap();
    let mut d = open(&root);
    fs::write(&d.home, "occupied").unwrap();
    assert!(d.edit("Keep this").is_err());
    assert!(matches!(d.request(), Err(Error::Invalid(_))));
    assert!(d.preview().is_err());
    assert_eq!(fs::read(&d.home).unwrap(), b"occupied");
    fs::remove_file(&d.home).unwrap();
    d.edit("Keep this").unwrap();
    assert!(d.edit(&"µ".repeat(2049)).is_err());
    assert!(d.preview().is_err());
    assert_eq!(open(&root).text(), "Keep this");
    d.edit("Shorter").unwrap();
    assert_eq!(open(&root).text(), "Shorter");
}

#[test]
fn an_unknown_delivery_survives_a_reopen_without_reenabling_start() {
    let root = tempfile::tempdir().unwrap();
    let mut d = open(&root);
    d.edit("Original").unwrap();
    let mut stale = open(&root);
    let id = format!("proposal-{}", "a".repeat(32));
    d.cursor.as_mut().unwrap().reserve(&d.drafts, &id).unwrap();

    assert!(matches!(stale.edit("Stale"), Err(Error::DraftConflict)));
    let mut restored = open(&root);
    let receipt = restored.reading().unwrap();
    assert_eq!(receipt.id, id);
    assert_eq!(receipt.phase, Phase::Unconfirmed);
    assert_eq!(receipt.question, "Original");
    assert!(restored.edit("New question").is_err());
    assert!(restored.start(&id, &AtomicBool::new(false)).is_err());
    assert!(!restored.home.join("daemon.sock").exists());

    assert_eq!(open(&root).reading().unwrap().id, id);
}

#[test]
fn a_definite_refusal_after_a_concurrent_edit_keeps_the_new_revision() {
    let root = tempfile::tempdir().unwrap();
    let mut desktop = open(&root);
    desktop.edit("First").unwrap();
    let cursor = desktop.cursor.as_mut().unwrap();
    cursor
        .reserve(&desktop.drafts, &format!("proposal-{}", "a".repeat(32)))
        .unwrap();
    let observer = open(&root);
    assert_eq!(observer.reading().unwrap().phase, Phase::Unconfirmed);
    let local = Local {
        directory: None,
        greeting: "intro",
    };
    desktop
        .drafts
        .save(
            cursor.draft().unwrap(),
            &Brief::new("Newer", None, false).unwrap(),
            &Standing::Absent,
            &local,
        )
        .unwrap()
        .unwrap();
    cursor.refused(&desktop.drafts).unwrap();
    let notice = observer.reading().unwrap();
    assert_eq!(notice.phase, Phase::Refused);
    assert_eq!(notice.question, "First");
    assert!(notice.detail.contains("not admitted"), "{}", notice.detail);
    assert!(matches!(
        cursor.verify(&desktop.drafts),
        Err(Error::DraftConflict)
    ));
    let restored = open(&root);
    assert_eq!(restored.text(), "Newer");
    assert!(restored.reading().is_none());
}

#[test]
fn an_unconfirmed_request_never_claims_a_later_edit_was_sent() {
    let root = tempfile::tempdir().unwrap();
    let mut desktop = open(&root);
    desktop.edit("First").unwrap();
    let cursor = desktop.cursor.as_mut().unwrap();
    let id = format!("proposal-{}", "c".repeat(32));
    cursor.reserve(&desktop.drafts, &id).unwrap();
    let local = Local {
        directory: None,
        greeting: "intro",
    };
    desktop
        .drafts
        .save(
            cursor.draft().unwrap(),
            &Brief::new("Second", None, false).unwrap(),
            &Standing::Absent,
            &local,
        )
        .unwrap()
        .unwrap();
    let mut restored = open(&root);
    let record = restored.reading().unwrap();
    assert_eq!(record.phase, Phase::Unconfirmed);
    assert_eq!(record.id, id);
    assert_eq!(record.question, "First");
    assert!(restored.preview().is_err());
    assert!(restored.edit("Another question").is_err());
    assert!(!restored.home.join("daemon.sock").exists());
    assert_eq!(
        desktop
            .drafts
            .load(cursor.draft_id())
            .unwrap()
            .brief
            .question(),
        "Second"
    );
}

#[test]
fn extended_drafts_remain_visible_without_overwriting_the_other_client() {
    for (context, review) in [(Some("New context"), false), (None, true)] {
        let root = tempfile::tempdir().unwrap();
        let mut desktop = open(&root);
        desktop.edit("First").unwrap();
        let original = desktop.cursor.as_ref().unwrap();
        let local = Local {
            directory: None,
            greeting: "intro",
        };
        let saved = desktop
            .drafts
            .save(
                original.draft().unwrap(),
                &Brief::new("Extended", context, review).unwrap(),
                &Standing::Absent,
                &local,
            )
            .unwrap()
            .unwrap();
        assert!(matches!(desktop.preview(), Err(Error::DraftConflict)));
        let mut restored = open(&root);
        assert_eq!(restored.text(), "Extended");
        assert!(matches!(restored.preview(), Err(Error::DraftScopeChanged)));
        assert!(matches!(
            restored.edit("New"),
            Err(Error::DraftScopeChanged)
        ));
        assert_eq!(restored.drafts.load(&saved.id).unwrap(), saved);
        assert!(!restored.home.join("daemon.sock").exists());
    }
}
