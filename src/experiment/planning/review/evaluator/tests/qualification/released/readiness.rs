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
    let consent = session::scripted_qualification(&root, screen, &["4824821"])
        .0
        .unwrap();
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
