use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;

const LOCAL: Local<'static> = Local {
    directory: None,
    greeting: "hello",
};

fn brief(question: &str) -> Brief {
    Brief::new(question, None, false).unwrap()
}

#[test]
fn reading_creates_nothing_and_the_first_save_creates_a_private_home() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let drafts = Drafts::new(home.clone());
    assert!(drafts.recent(5).unwrap().is_empty());
    assert!(drafts.greeting().unwrap().is_none());
    let absent = format!("draft-{}", "0".repeat(32));
    assert!(
        drafts
            .load(&absent)
            .unwrap_err()
            .to_string()
            .contains(&absent)
    );
    assert!(!home.exists());

    let draft = drafts
        .create(&brief("Why?"), &Origin::Typed, &LOCAL)
        .unwrap();
    assert_eq!(draft_id(&draft.id), Some(&*draft.id));
    assert_eq!(drafts.load(&draft.id).unwrap(), draft);
    assert_eq!(drafts.greeting().unwrap().as_deref(), Some("hello"));
    assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    // An existing home without drafts stays as it was.
    let empty = root.path().join("empty");
    fs::create_dir(&empty).unwrap();
    fs::set_permissions(&empty, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(Drafts::new(empty.clone()).recent(5).unwrap().is_empty());
    assert!(empty.read_dir().unwrap().next().is_none());
}

#[test]
fn a_stale_edit_never_replaces_a_newer_one() {
    let root = tempfile::tempdir().unwrap();
    let drafts = Drafts::new(root.path().join("home"));
    let first = drafts
        .create(&brief("one"), &Origin::Typed, &LOCAL)
        .unwrap();
    let other = drafts
        .create(&brief("other"), &Origin::Typed, &LOCAL)
        .unwrap();
    let newer = drafts
        .save(&first, &brief("two"), &Standing::Absent, &LOCAL)
        .unwrap()
        .unwrap();
    assert!(
        drafts
            .save(&first, &brief("stale"), &Standing::Absent, &LOCAL)
            .unwrap()
            .is_none()
    );
    assert_eq!(drafts.load(&first.id).unwrap(), newer);
    assert_eq!(newer.brief, brief("two"));
    assert_eq!(drafts.load(&other.id).unwrap(), other);
    assert!(
        drafts
            .save(&newer, &brief("three"), &Standing::Absent, &LOCAL)
            .unwrap()
            .is_some()
    );
    let recent = drafts.recent(1).unwrap();
    assert_eq!(recent.len(), 1);
}

#[test]
fn where_a_draft_began_stays_with_it_and_must_be_known() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let drafts = Drafts::new(home.clone());
    let file = Origin::File {
        path: Some("research/why.toml".into()),
        sha256: "0".repeat(64),
    };
    let typed = drafts
        .create(&brief("one"), &Origin::Typed, &LOCAL)
        .unwrap();
    let opened = drafts.create(&brief("two"), &file, &LOCAL).unwrap();
    assert_eq!((&typed.origin, &opened.origin), (&Origin::Typed, &file));
    assert_eq!(drafts.load(&opened.id).unwrap(), opened);
    let edited = drafts
        .save(&opened, &brief("three"), &Standing::Absent, &LOCAL)
        .unwrap()
        .unwrap();
    assert_eq!(edited.origin, file);
    assert_eq!(drafts.recent(1).unwrap()[0].origin, file);

    // A file without a digest, or a kind from elsewhere, is not a gap.
    let db = Connection::open(home.join(DATABASE)).unwrap();
    let set = |sql: &str| db.execute(sql, [&typed.id]);
    assert!(set("UPDATE drafts SET origin='file' WHERE id=?").is_err());
    assert!(set("UPDATE drafts SET origin='pasted' WHERE id=?").is_err());
    db.pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    set("UPDATE drafts SET origin='pasted' WHERE id=?").unwrap();
    let error = drafts.load(&typed.id).unwrap_err().to_string();
    assert!(error.contains("origin"), "{error}");
    assert!(drafts.recent(5).is_err());
    assert_eq!(drafts.load(&opened.id).unwrap().origin, file);
}

#[test]
fn unusable_storage_is_reported_without_the_question() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let drafts = Drafts::new(home.clone());
    let saved = drafts
        .create(&brief("secret"), &Origin::Typed, &LOCAL)
        .unwrap();

    let refused = |expected: &str| {
        for error in [
            drafts
                .create(&brief("secret"), &Origin::Typed, &LOCAL)
                .unwrap_err(),
            drafts
                .save(&saved, &brief("secret"), &Standing::Absent, &LOCAL)
                .unwrap_err(),
        ] {
            let error = error.to_string();
            assert!(
                error.contains(expected) && !error.contains("secret"),
                "{error}"
            );
        }
    };

    fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
    refused("0700");
    assert!(drafts.load(&saved.id).is_err());
    // Recorded history stays readable when the home is locked down.
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(drafts.load(&saved.id).unwrap(), saved);
    refused("0700");
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();

    let file = home.join(DATABASE);
    let db = Connection::open(&file).unwrap();
    db.pragma_update(None, "user_version", FORMAT + 1).unwrap();
    drop(db);
    refused("newer tho");
    fs::write(&file, "damaged").unwrap();
    assert!(drafts.recent(5).is_err());
    refused("database");
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("elsewhere", &file).unwrap();
    refused("regular file");
    assert!(!home.join("elsewhere").exists());
}
