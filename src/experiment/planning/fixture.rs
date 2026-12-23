//! An intact ST.2h home around the pinned v1 proposal. Its first review
//! write takes the same upgrade path as a researcher's older storage.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use rusqlite::Connection;

use super::{Brief, Drafts, Origin, digest, record::Record};
use crate::experiment::session::drafts::Local;

pub(in crate::experiment) const PROPOSAL: &str = include_str!("tests/v1/proposal.json");

/// A file identity for admission and replay tests. Nothing launches it.
pub(super) fn program(home: &Path) {
    let path = home.join("offline");
    fs::write(&path, []).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// An eligible plan for terminal and interruption tests. No provider is used.
pub(in crate::experiment) fn reviewed(home: &Path) -> (String, String) {
    let (draft, proposal) = original(home);
    super::review::seed(home, &proposal);
    (draft, proposal)
}

/// Returns the draft ID and the proposal ID.
pub(in crate::experiment) fn original(home: &Path) -> (String, String) {
    let record: Record = serde_json::from_str(PROPOSAL).unwrap();
    let i = &record.inputs;
    let local = Local {
        directory: None,
        greeting: "hi",
    };
    let drafts = Drafts::new(home.into());
    drafts
        .create_with(
            &Brief::frozen(&i.brief).unwrap(),
            &Origin::Typed,
            &local,
            None,
        )
        .unwrap();
    let db = drafts.history().unwrap().unwrap();
    db.execute(
        "UPDATE drafts SET id=?,directory=?,directory_id=?",
        (&i.draft_id, &i.directory, &i.directory_id),
    )
    .unwrap();
    insert(&db, PROPOSAL.trim_end().as_bytes());
    db.execute_batch(
        "DROP TABLE proposal_heads; DROP TABLE review_heads; DROP TABLE review_events;
        PRAGMA user_version=2;",
    )
    .unwrap();
    (i.draft_id.clone(), i.id.clone())
}

/// Store one exact record without a reference, as every build before
/// format 4 did.
pub(super) fn insert(db: &Connection, body: &[u8]) {
    let record: Record = serde_json::from_slice(body).unwrap();
    let i = &record.inputs;
    db.execute(
        "INSERT INTO proposals(id,draft,number,held,sha256,body) VALUES(?,?,?,?,?,?)",
        (
            &i.id,
            &i.draft_id,
            i.number,
            record.held(),
            digest(body),
            body,
        ),
    )
    .unwrap();
}

/// Take an upgraded home back to the storage that ST.2i wrote.
pub(super) fn format_3(db: &Connection) {
    db.execute_batch("DROP TABLE proposal_heads; PRAGMA user_version=3;")
        .unwrap();
}
