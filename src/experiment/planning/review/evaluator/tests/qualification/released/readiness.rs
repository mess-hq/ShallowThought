//! Preview and admission both require a usable workspace and free slot.

use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn mode(path: &Path, bits: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
}

fn installed(path: &Path) -> std::result::Result<go::Selection, &'static str> {
    go::workspace::lab(path).map_err(|_| "Check home and boundary permissions")?;
    Ok(selection())
}

#[test]
fn inspection_only_directories_do_not_offer_or_consume_consent() {
    let home = walkthrough();
    let lab = &home.lab;
    let root = lab.home.canonicalize().unwrap();
    let directory = root.join("go-boundary-v1");
    fs::create_dir(&directory).unwrap();
    mode(&directory, 0o700);
    let review = lab.read();
    let before = lab.saved();
    let preview = || Preview::check(&root, &review, installed);
    let screen = preview().unwrap();
    let consent = screen.confirm();
    let b = consent.record.terms.boundary.as_ref().unwrap();

    for path in [&directory, &root] {
        mode(path, 0o500);
        let Err(reason) = preview() else {
            panic!("prompt for an inspection-only directory")
        };
        assert!(reason.contains("permissions") && reason.contains("0 starts"));
        let lock = Arc::new(HomeLock::held(&root));
        let policy =
            Policy::installed(&root, b.issued_ms, b.issued_tick, selection(), installed).unwrap();
        assert!(
            Job::claim(
                &lock,
                &consent,
                &"a".repeat(32),
                policy,
                Signals::system().unwrap()
            )
            .is_err()
        );
        mode(path, 0o700);
        assert_eq!(lab.saved(), before);
        assert!(!storage::held(&lab.db()).unwrap());
        assert_eq!(lab.version(), 8);
    }

    assert!(preview().is_ok());
    assert!(fs::read_dir(directory).unwrap().next().is_none());
}

#[test]
fn an_unresolved_managed_run_blocks_preview_without_repair_or_spend() {
    let home = walkthrough();
    let lab = &home.lab;
    let review = lab.read();
    let preview = || Preview::check(&lab.home, &review, |_| Ok(selection()));
    let before = lab.saved();
    let path = lab.home.join("runs.sqlite3");
    assert!(preview().is_ok());
    assert!(!path.exists());
    let index = rusqlite::Connection::open(&path).unwrap();
    index.execute_batch(
        "CREATE TABLE runs (id TEXT PRIMARY KEY, destination TEXT NOT NULL UNIQUE, provisional INTEGER NOT NULL) STRICT;",
    ).unwrap();
    index
        .execute(
            "INSERT INTO runs VALUES ('unresolved', ?, 1)",
            [lab.home.join("missing").to_str().unwrap()],
        )
        .unwrap();
    drop(index);
    let saved = fs::read(&path).unwrap();
    let Err(reason) = preview() else {
        panic!("prompt while the managed execution slot is unavailable")
    };
    assert!(reason.contains("tho list") && reason.contains("0 starts"));
    assert_eq!(fs::read(path).unwrap(), saved);
    assert_eq!(lab.saved(), before);
    assert!(!storage::held(&lab.db()).unwrap());
    assert_eq!(lab.version(), 8);
}

#[test]
fn qualification_rechecks_the_assignment_without_recovering_a_hot_journal() {
    use crate::experiment::session::Drafts;

    let home = walkthrough();
    let lab = &home.lab;
    let review = lab.read();
    let [database, journal] = crate::experiment::tests::interrupt_draft_write(&lab.home);
    // A writer can also die just before the capability check.
    assert!(Drafts::new(lab.home.clone()).can_update().unwrap());
    let Err(reason) = Preview::check(&lab.home, &review, |_| Ok(selection())) else {
        panic!("offered a grant from an interrupted write");
    };
    assert!(reason.contains("No grant · 0 starts"), "{reason}");
    assert!(fs::read(lab.home.join("drafts.sqlite3")).unwrap() == database);
    assert!(fs::read(lab.home.join("drafts.sqlite3-journal")).unwrap() == journal);
}

#[test]
fn a_read_only_journal_still_explains_the_draft_but_cannot_offer_consent() {
    use rusqlite::{Connection, OpenFlags};

    let mut home = walkthrough();
    home.trust.policy = Some(policy(&home));
    let lab = &home.lab;
    let root = lab.home.canonicalize().unwrap();
    let directory = root.join("go-boundary-v1");
    fs::create_dir(&directory).unwrap();
    mode(&directory, 0o700);
    let path = root.join("drafts.sqlite3");
    let review = lab.read();
    let preview = || Preview::check(&root, &review, installed);
    let before = fs::read(&path).unwrap();
    assert!(preview().is_ok());
    mode(&path, 0o400);

    let copy = lab.read();
    assert_eq!(
        copy.evaluator(None, Part::Checks),
        review.evaluator(None, Part::Checks)
    );
    assert_eq!(
        copy.evaluator(Some(1), Part::History),
        review.evaluator(Some(1), Part::History)
    );

    // A privileged test account may still open 0400 for writing. Force
    // SQLite's read-only connection on every host as a separate control.
    if !rustix::process::geteuid().is_root() {
        let Err(reason) = preview() else {
            panic!("prompt for a read-only draft journal")
        };
        assert!(
            reason.contains("read-only") && reason.contains("No grant · 0 starts"),
            "{reason}"
        );
    }

    let mut db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert!(matches!(
        home.trust.preview(&mut db, &home.signals),
        Err(Failure::ReadOnlyJournal)
    ));
    assert!(!storage::held(&db).unwrap());
    drop(db);
    assert_eq!(fs::read(&path).unwrap(), before);
    mode(&path, 0o600);
    assert!(home.trust.preview(&mut lab.db(), &home.signals).is_ok());
    assert!(preview().is_ok());
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(fs::read_dir(directory).unwrap().next().is_none());
}
