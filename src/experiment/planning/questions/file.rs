//! A preview retains a lookup key and a commitment, never launch settings,
//! permission or attachment bodies. Only admission consumes the commitment.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde_json::json;

use super::super::{
    Inputs, Standing, Submission,
    contract::{Request, Role},
    hash, head, journal, review,
};
use super::*;
use crate::experiment::{definition::agents::Preferences, session::drafts};

pub(super) struct Pending {
    pub draft: String,
    pub revision: i64,
    pub sha256: String,
}

pub(crate) fn plan(path: &Path, json: bool) -> Result<String, Error> {
    let question = Question::open(path)?;
    let home = service::home_path()?;

    if let Some(seconds) = question.file.planning_seconds
        && let Ok(config) = Preferences::load(&home)
    {
        super::super::settings::check_limit(seconds, config.seconds())?;
    }

    let draft = question.save(&home)?;

    let Ok(launches) = Launches::prepare(&home, &draft.id, Need::Both) else {
        // Without the resolved login directories we cannot safely open
        // attachments. Do not issue an ID that could acquire recipients later.
        return Step::new("setup_required", "agents_unavailable", Action::Decide("setup")).render(
            "preview",
            json!({
                "state": "setup_required", "request_id": null,
                "draft_id": draft.id, "revision": draft.revision,
                "brief": draft.brief.definition()?,
                "declarations": question.file.attachments,
                "planning_seconds": question.file.planning_seconds,
                "reason": "Cannot verify the planner and methodology reviewer. Attachments have not been opened.",
                "next": "Check environment.toml, the assigned profiles, executables and login directories. Preview again."
            }),
            json,
        );
    };

    let offer = question.freeze(&home, &draft, launches)?;
    let preview = &offer.preview;
    let sha = terms(&preview.inputs, &preview.standing)?;
    let result = disclose(&offer, &sha, json)?;
    remember(&home, &preview.inputs, &sha)?;
    Ok(result)
}

pub(crate) fn submit(
    path: &Path,
    id: &str,
    json: bool,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let job = reopen(&service::home_path()?, path, id)?;
    let receipt = status::accepted(id, &job.inputs.draft_id, job.inputs.revision, None, json)?;
    dispatch(Task::Propose(Box::new(job)), id, cancel)?;
    Ok(receipt)
}

fn disclose(offer: &Offer, sha: &str, json: bool) -> Result<String, Error> {
    let preview = &offer.preview;
    let i = &preview.inputs;
    let reviewer = i
        .reviewer
        .as_ref()
        .ok_or_else(super::super::settings::unbound)?;
    let snapshot = i.attachments.as_ref();
    let selection = (!preview.excerpts.is_empty())
        .then(|| Request::new(Role::Select, &i.brief, &i.inventory, &[]));
    Step::new("awaiting_approval", "planning_grant_required", Action::Decide("planning_grant")).render(
        "preview",
        json!({
            "state": "preview", "request_id": i.id,
            "draft_id": i.draft_id, "revision": i.revision,
            "terms_sha256": sha, "brief": i.brief,
            "manifest_sha256": snapshot.map(Snapshot::manifest_sha256),
            "attachments": snapshot.map(Snapshot::manifest).unwrap_or_default(),
            "eligible": preview.excerpts,
            "selection": selection,
            "planner": preview.agent(&i.profile, &i.runtime)?,
            "methodology_reviewer": preview.agent(&reviewer.profile, &reviewer.runtime)?,
            "max_calls": i.calls, "planning_seconds": i.seconds, "ceiling_seconds": offer.ceiling,
            "reason": "The planner selects from labels when present, then gets the brief and selected excerpts. Only a proposal triggers methodology review of the brief, proposal and selected excerpts. Login and cost are unchecked. The deadline covers all calls. No experiment.",
            "next": "Review the disclosure. Only with separate planning permission use tho run FILE --request REQUEST_ID --grant-planning --detach --json."
        }),
        json,
    )
}

fn remember(home: &Path, i: &Inputs, sha: &str) -> Result<(), Error> {
    let mut db = journal::open(home)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let saved = drafts::read(&tx, &i.draft_id)?.ok_or_else(stale)?;

    if !i.matches(&saved) || i.number != 1 || head::next(&tx, &i.draft_id)? != 1 {
        return Err(stale());
    }

    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS question_previews(
            id TEXT PRIMARY KEY, draft TEXT NOT NULL UNIQUE REFERENCES drafts(id),
            revision INTEGER NOT NULL, sha256 TEXT NOT NULL
        ) STRICT;",
    )?;
    tx.execute(
        "INSERT INTO question_previews VALUES(?,?,?,?)",
        (&i.id, &i.draft_id, i.revision, sha),
    )?;
    tx.commit()?;
    Ok(())
}

pub(super) fn reopen(home: &Path, path: &Path, id: &str) -> Result<Submission, Error> {
    let drafts = Drafts::new(home.to_owned());
    let mut db = drafts.inspection()?.ok_or_else(Problem::missing)?;
    let tx = db.transaction()?;
    let Some(pending) = pending(&tx, id)? else {
        if admitted(&tx, id)? {
            return Err(Problem::report(
                Step::new("accepted", "already_admitted", Action::Inspect("status")),
                format!("already admitted. Check tho status {id} --json. Do not retry"),
            ));
        }

        return Err(Problem::missing());
    };
    let draft = drafts::read(&tx, &pending.draft)?.ok_or_else(stale)?;

    if draft.revision != pending.revision || head::next(&tx, &draft.id)? != 1 {
        return Err(stale());
    }

    drop(tx);
    let question = Question::open(path).map_err(|_| stale())?;

    if question.origin != draft.origin || question.file.brief != draft.brief {
        return Err(stale());
    }

    let launches = Launches::prepare(home, &draft.id, Need::Both).map_err(|_| stale())?;
    let mut preview = question
        .freeze(home, &draft, launches)
        .map_err(|_| stale())?
        .preview;

    if terms(&preview.inputs, &preview.standing)? != pending.sha256 {
        return Err(stale());
    }

    preview.inputs.id = id.into();
    let mut job = preview.grant()?;
    job.reviewed_sha256 = Some(pending.sha256);
    Ok(job)
}

pub(super) fn admitted(db: &Connection, id: &str) -> Result<bool, Error> {
    Ok(journal::exists(db)?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM proposals WHERE id=?)",
            [id],
            |r| r.get::<_, bool>(0),
        )?)
}

pub(super) fn pending(db: &Connection, id: &str) -> Result<Option<Pending>, Error> {
    if !db.table_exists(None, "question_previews")? {
        return Ok(None);
    }

    let preview = db
        .query_row(
            "SELECT draft,revision,sha256 FROM question_previews WHERE id=?",
            [id],
            |row| {
                Ok(Pending {
                    draft: row.get(0)?,
                    revision: row.get(1)?,
                    sha256: row.get(2)?,
                })
            },
        )
        .optional()?;

    if let Some(p) = &preview
        && (drafts::draft_id(&p.draft).is_none()
            || p.revision <= 0
            || !super::super::sha256(&p.sha256))
    {
        return Err(invalid("damaged question preview"));
    }

    Ok(preview)
}

/// Runs inside Journal::admit. A refusal or a failed insert rolls back the
/// deletion. Ordinary in-memory clients have no cross-process commitment.
pub(in crate::experiment::planning) fn consume(
    db: &Connection,
    job: &Submission,
) -> Result<(), Error> {
    let i = &job.inputs;
    let saved = pending(db, &i.id)?;
    let Some(sha) = &job.reviewed_sha256 else {
        return if saved.is_none() {
            Ok(())
        } else {
            Err(stale())
        };
    };
    let saved = saved.ok_or_else(stale)?;

    if saved.draft != i.draft_id
        || saved.revision != i.revision
        || saved.sha256 != *sha
        || terms(i, &job.standing)? != *sha
        || db.execute("DELETE FROM question_previews WHERE id=?", [&i.id])? != 1
    {
        return Err(stale());
    }

    Ok(())
}

fn terms(inputs: &Inputs, standing: &Standing) -> Result<String, Error> {
    // Equivalent disclosures compare equal. The journal binds the two
    // random lookup keys separately, and the grant covers the exact inputs.
    let mut i = inputs.clone();
    i.id.clear();
    i.draft_id.clear();
    hash(&(
        "question-preview-v1",
        &i,
        standing,
        Request::new(Role::Select, &i.brief, &i.inventory, &[]).instructions,
        Request::new(Role::Propose, &i.brief, &i.inventory, &[]).instructions,
        review::INSTRUCTIONS,
        Role::Select.schema(),
        Role::Propose.schema(),
        review::Role::Methodology.schema(),
    ))
}

fn stale() -> Error {
    Problem::refusal(
        "stale_preview",
        "status",
        "unknown request or changed question, files, revision or settings. Check the ID and request a fresh preview",
    )
}

pub(super) fn dispatch(job: Task, id: &str, cancel: &AtomicBool) -> Result<(), Error> {
    match service::plan(job, cancel) {
        Err(Error::PlanningReceiptUnconfirmed(_)) => Err(Problem::report(
            Step::new(
                "delivery_unknown",
                "receipt_unconfirmed",
                Action::Reconcile("status"),
            ),
            format!("receipt unconfirmed. Check tho status {id} --json in this home. Do not retry"),
        )),
        // An opaque owner error can follow a committed admission if the
        // worker could not start. Only a journal read can distinguish it
        // from an error before admission.
        Err(_) => Err(Problem::report(
            Step::new(
                "delivery_unknown",
                "dispatch_failed",
                Action::Reconcile("status"),
            ),
            format!(
                "Cannot confirm admission. Check tho status {id} --json in this home. Do not retry."
            ),
        )),
        Ok(()) => Ok(()),
    }
}
