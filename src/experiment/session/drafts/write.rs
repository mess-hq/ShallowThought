//! Mutate the canonical draft in the same transaction as the calling
//! client's metadata. A stale revision cannot retire a newer approval.

use std::path::Path;

use rusqlite::Transaction;

use super::{Brief, Draft, Error, Origin, Selection, Standing, directory_id, invalid, read};
use crate::experiment::{definition::agents::Stored, store};

pub(super) fn insert(
    db: &Transaction<'_>,
    brief: &Brief,
    origin: &Origin,
    directory: Option<&Path>,
    selected: Option<&Selection>,
) -> Result<Draft, Error> {
    let id = format!("draft-{}", store::random_id(db)?);
    let now = now()?;
    let (kind, path, sha256) = origin.columns();
    let root = directory
        .and_then(|p| p.symlink_metadata().ok())
        .filter(|m| m.is_dir())
        .map(|m| directory_id(&m));
    db.execute(
        "INSERT INTO drafts(id,revision,question,context,review_required,directory,
            origin,origin_path,origin_sha256,created_ms,updated_ms,directory_id)
         VALUES (?1,1,?2,?3,?4,?5,?6,?7,?8,?9,?9,?10)",
        (
            &id,
            brief.question(),
            brief.context(),
            brief.review_required(),
            directory.and_then(Path::to_str),
            kind,
            path,
            sha256,
            now,
            root,
        ),
    )?;

    if let Some(selected) = selected {
        Stored::write(db, &id, selected)?;
    }

    read(db, &id)?.ok_or_else(|| invalid("the draft was not stored"))
}

pub(super) fn replace(
    db: &Transaction<'_>,
    seen: &Draft,
    brief: &Brief,
    standing: &Standing,
) -> Result<Option<Draft>, Error> {
    let missing = || invalid("this draft is no longer in the private home");

    if read(db, &seen.id)?.ok_or_else(missing)?.revision != seen.revision {
        return Ok(None);
    }

    standing.check(db, &seen.id)?;
    db.execute(
        "UPDATE drafts SET revision=revision+1,question=?,context=?,review_required=?,updated_ms=?
         WHERE id=?",
        (
            brief.question(),
            brief.context(),
            brief.review_required(),
            now()?,
            &seen.id,
        ),
    )?;
    let saved = read(db, &seen.id)?.ok_or_else(missing)?;
    Ok(Some(saved))
}

fn now() -> Result<i64, Error> {
    i64::try_from(store::now_ms()?).map_err(|_| invalid("the system clock is out of range"))
}
