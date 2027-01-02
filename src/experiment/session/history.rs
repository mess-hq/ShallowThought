//! Offline access by durable ID, independent of the desktop bookmark.
//! Read the draft, request and review in one snapshot. This path cannot
//! start the owner, select credentials, repair a journal or record a grant.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction};

use super::{Draft, Drafts, Error, Origin, drafts, invalid};
use crate::experiment::{
    escape::{diagnostic, displayed},
    planning::{
        self, History,
        review::{
            Review,
            evaluator::{Part, qualification},
        },
    },
    service,
};

const PAGE: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum View {
    Request,
    Attachments,
    Plan,
    Method,
    Diff,
    Sources,
    Review,
    Perspectives,
    Evaluator,
    Checks,
    Contract,
    Controls,
    Blind,
    Validation,
    Source,
    References,
    Preparations,
    Qualification,
    Evidence,
    Raw,
}

impl View {
    fn read(self, review: &Review, number: Option<usize>) -> Result<String, Error> {
        if matches!(self, Self::Plan | Self::Method | Self::Diff)
            && number.is_some_and(|n| n > review.number())
        {
            return Err(invalid("no such plan revision. See the review view"));
        }

        let part = match self {
            Self::Plan => return Ok(review.show_plan(number)),
            Self::Method => return Ok(review.method(number)),
            Self::Diff => return Ok(review.diff(number)),
            Self::Sources => return Ok(review.sources()),
            Self::Review => return Ok(review.history()),
            Self::Perspectives => {
                let n = number.ok_or_else(|| invalid("missing round number"))?;

                if review.round_missing(n) {
                    return Err(invalid("no such perspectives round. See the review view"));
                }

                return Ok(review.perspectives(n));
            }
            Self::Evaluator => Part::Summary,
            Self::Checks => Part::Checks,
            Self::Contract => Part::Contract,
            Self::Controls => Part::Controls,
            Self::Blind => Part::Blind,
            Self::Validation => Part::Validation,
            Self::Source => Part::Source,
            Self::References => Part::References,
            Self::Preparations => Part::History,
            _ => return Err(invalid("expected a review view")),
        };

        if number.is_some_and(|n| review.preparation_missing(n)) {
            return Err(invalid(
                "no such evaluator preparation. See the preparations view",
            ));
        }

        Ok(review.evaluator(number, part))
    }
}

pub(crate) fn draft_id(text: &str) -> Result<String, &'static str> {
    drafts::draft_id(text)
        .map(str::to_owned)
        .ok_or("expected a draft ID from tho history")
}

pub(crate) fn id(text: &str) -> Result<String, &'static str> {
    if drafts::draft_id(text).is_some()
        || (text.starts_with("proposal-") && planning::request_id(text))
    {
        return Ok(text.to_owned());
    }

    Err("expected a complete draft or proposal ID from tho history")
}

pub(crate) fn accounting_id(text: &str) -> Result<String, &'static str> {
    planning::request_id(text)
        .then(|| text.to_owned())
        .ok_or("expected the full unsettled proposal-, review-, round- or prepare- ID from tho history DRAFT_ID")
}

/// A machine result must identify one settled comparison. Never project a
/// raw history view or substitute another entry when verification fails.
pub(crate) fn result(id: &str, pin: &str) -> Result<String, Error> {
    let home = service::home_path()?;

    let missing = || {
        planning::questions::Problem::refusal(
            "evidence_not_found",
            "home",
            "No comparison here. Check the original ID and private home.",
        )
    };

    let mut db = Drafts::new(home.clone())
        .inspection()?
        .ok_or_else(missing)?;
    let tx = db.transaction()?;
    let saved = History::for_question(&tx, &home, id)?;
    let review = saved.review.ok_or_else(missing)?;
    review.verified_result(&tx, pin)
}

pub(crate) fn inspect(
    id: Option<&str>,
    before: Option<&str>,
    view: Option<View>,
    number: Option<u32>,
    pin: Option<&str>,
) -> Result<String, Error> {
    let home = service::home_path()?;
    let Some(mut db) = Drafts::new(home.clone()).inspection()? else {
        if id.is_some() || before.is_some() {
            return Err(invalid("no saved questions in this private home"));
        }

        return Ok(String::new());
    };
    let tx = db.transaction()?;
    let Some(id) = id else {
        return list(&tx, before);
    };

    let text = if drafts::draft_id(id).is_some() {
        draft(&tx, &home, id, number, view.is_some())?
    } else {
        proposal(tx, &home, id, view, number.map(|n| n as usize), pin)?
    };

    // Source and reference views may contain combining marks. Keep the
    // exact program bytes under the same display rules as the author.
    if crate::experiment::worker::reviewable(&text) {
        Ok(text)
    } else {
        Ok(displayed(&text))
    }
}

fn list(db: &Connection, before: Option<&str>) -> Result<String, Error> {
    let cursor = before
        .map(|id| {
            db.query_row(
                "SELECT updated_ms,rowid FROM drafts WHERE id=?",
                [id],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
            .ok_or_else(|| invalid("no such draft in this private home"))
        })
        .transpose()?;
    let (time, row) = cursor.unzip();
    let mut query = db.prepare(
        "SELECT id,revision,question FROM drafts
         WHERE ?1 IS NULL OR (updated_ms,rowid) < (?1,?2)
         ORDER BY updated_ms DESC,rowid DESC LIMIT ?3",
    )?;
    let mut rows = query.query((time, row, (PAGE + 1) as i64))?;
    let mut lines = Vec::new();
    let mut last = String::new();

    while let Some(row) = rows.next()? {
        if lines.len() == PAGE {
            lines.push(format!("More: tho history --before {last}"));
            break;
        }

        last = row.get(0)?;

        if drafts::draft_id(&last).is_none() {
            return Err(invalid("damaged draft ID"));
        }

        let revision: i64 = row.get(1)?;
        let question: String = row.get(2)?;
        lines.push(format!(
            "{last}  r{revision}  {}",
            diagnostic(&question, 100)
        ));
    }

    Ok(lines.join("\n"))
}

fn draft(
    db: &Connection,
    home: &Path,
    id: &str,
    number: Option<u32>,
    request: bool,
) -> Result<String, Error> {
    let saved = drafts::read(db, id)
        .and_then(|d| d.ok_or_else(|| invalid("no such draft in this private home")));
    let history = History::for_draft(db, home, id, number.map(i64::from));

    if request {
        return history?
            .map(|h| h.details(saved.as_ref().ok()))
            .ok_or_else(|| invalid("no such request for this draft"));
    }

    // The editable draft has its own record. A damaged latest request
    // cannot erase it or make an older request current.
    let verified = matches!(history, Ok(Some(_)));

    let (status, calls) = match history {
        Ok(Some(history)) => (
            history.summary(saved.as_ref().ok()),
            history.missing_parent_calls(db, home),
        ),
        Ok(None) => {
            let calls = Review::calls_without_plan(db, home, id, None);

            let status = if calls.is_empty() {
                "No planning request recorded."
            } else {
                "Cannot verify planning history. Preserve the journal."
            };

            (status.into(), calls)
        }
        Err(error) => (
            format!(
                "Cannot verify planning history ({}).\n\
                 Inspect an earlier request with tho history {id} request N",
                diagnostic(&error.to_string(), 512)
            ),
            Review::calls_without_plan(db, home, id, None),
        ),
    };

    let heading = match saved {
        Ok(draft) => describe(&draft),
        Err(_) if verified => id.to_owned(),
        Err(_) if !calls.is_empty() => format!("{id} · Cannot verify the editable draft."),
        Err(error) => return Err(error),
    };

    let mut lines = vec![heading, status];
    lines.extend(calls);
    Ok(lines.join("\n"))
}

pub(super) fn describe(saved: &Draft) -> String {
    let mut fields = vec![
        format!("{} · revision {}", saved.id, saved.revision),
        format!(
            "Question  {}",
            displayed(saved.brief.question()).replace('\n', "\n          ")
        ),
    ];

    if let Some(context) = saved.brief.context() {
        fields.push(format!(
            "Context   {}",
            displayed(context).replace('\n', "\n          ")
        ));
    }

    if let Some(directory) = &saved.directory {
        fields.push(format!("Asked in  {}", diagnostic(directory, 4096)));
    }

    if let Origin::File { path, sha256 } = &saved.origin {
        fields.push(format!(
            "Source    {} · SHA-256 {}",
            diagnostic(path.as_deref().unwrap_or("file"), 4096),
            diagnostic(sha256, 64)
        ));
    }

    if saved.brief.review_required() {
        fields.push("Evaluator review requested before experiments.".into());
    }

    fields.join("\n")
}

fn proposal(
    tx: Transaction<'_>,
    home: &Path,
    id: &str,
    view: Option<View>,
    number: Option<usize>,
    pin: Option<&str>,
) -> Result<String, Error> {
    let history = History::for_proposal(&tx, home, id)?;

    if view == Some(View::Attachments) {
        return history.attachments(pin);
    }

    if view == Some(View::Request) || (view.is_none() && history.review.is_none()) {
        let saved = drafts::read(&tx, history.draft()).ok().flatten();
        return Ok(history.details(saved.as_ref()));
    }

    let review = history
        .review
        .ok_or_else(|| invalid("this request produced no plan"))?;
    let Some(view) = view else {
        return Ok(review.open_plan());
    };

    match view {
        View::Qualification => {
            // The owner may need to commit before it can answer the slot
            // probe. The preview rechecks the assignment in a fresh snapshot.
            drop(tx);
            qualification::Preview::open(home, &review)
                .map(qualification::Preview::discard)
                .map_err(invalid)
        }
        View::Evidence | View::Raw => review.inspect_experiment(&tx, view == View::Raw, pin),
        _ => view.read(&review, number),
    }
}
