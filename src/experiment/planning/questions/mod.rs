//! Shared entry point for portable questions and explicit in-memory selections.
//! A client can consume an in-memory offer or bind its digest to the private
//! draft for revalidation by a separate submitting process.

mod contract;
mod file;
mod snapshot;
mod status;

use std::fmt;
use std::path::{Path, PathBuf, absolute};
use std::sync::atomic::AtomicBool;

use super::{
    Brief, Draft, Drafts, Error, Frozen, History, Launches, Need, Origin, Preview, Task, digest,
    invalid,
    inventory::{Excerpt, Root},
};
use crate::experiment::{
    definition::{DEFINITION_LIMIT, agents::Selection},
    process, service,
    session::{QuestionFile, drafts::Local},
};

pub use contract::Problem;
pub(crate) use contract::{Action, Step};
pub(super) use file::consume;
pub(crate) use file::{plan, submit};
pub(super) use snapshot::MAX_SUBMISSION;
pub use snapshot::{Attachment, Entry, Purpose, Recipients, Snapshot};
#[cfg(test)]
pub(super) use status::{check_blocked_status, check_provider_successor, check_status};
pub(crate) use status::{experiment, status};

pub struct Question {
    file: QuestionFile,
    origin: Origin,
    directory: PathBuf,
    root: Root,
    document: Option<String>,
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Question").finish_non_exhaustive()
    }
}

impl Question {
    /// Resolve the document once. Pin its parent across agent resolution so
    /// a renamed directory cannot silently substitute another project.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let path = absolute(path)?;
        let directory = path.parent().ok_or_else(unavailable)?.to_owned();
        let root = Root::open(&directory, None, &[]).map_err(|_| unavailable())?;
        let name = path.file_name().ok_or_else(unavailable)?;
        let (document, bytes) = root
            .read(Path::new(name), DEFINITION_LIMIT)
            .map_err(|_| unavailable())?;
        let file = QuestionFile::parse(&bytes)?;
        snapshot::validate(file.attachments.iter())?;

        if file
            .attachments
            .iter()
            .any(|a| name.eq_ignore_ascii_case(&a.path))
        {
            return Err(invalid("cannot attach the question document"));
        }

        Ok(Self {
            file,
            origin: Origin::File {
                path: None,
                sha256: digest(&bytes),
            },
            directory,
            root,
            document: Some(document),
        })
    }

    /// The equivalent selection from a project editor. No project discovery.
    pub fn new(
        directory: &Path,
        question: &str,
        context: Option<&str>,
        review_required: bool,
        attachments: Vec<Attachment>,
    ) -> Result<Self, Error> {
        let directory = absolute(directory)?;
        Ok(Self {
            file: QuestionFile {
                brief: Brief::new(question, context, review_required)?,
                selected: None,
                attachments,
                planning_seconds: None,
            },
            origin: Origin::Typed,
            root: Root::open(&directory, None, &[]).map_err(|_| unavailable())?,
            directory,
            document: None,
        })
    }

    pub fn preview(self) -> Result<Offer, Error> {
        let home = service::home_path()?;
        let draft = self.save(&home)?;
        let launches = Launches::prepare(&home, &draft.id, Need::Both)?;
        self.freeze(&home, &draft, launches)
    }

    fn save(&self, home: &Path) -> Result<Draft, Error> {
        let selected = Selection::initial(home, self.file.selected.as_ref());
        // A later session must never interpret this project as permission
        // to offer directory discovery for the imported draft.
        let local = Local {
            directory: None,
            greeting: "question",
        };
        Drafts::new(home.to_owned()).create_with(
            &self.file.brief,
            &self.origin,
            &local,
            selected.as_ref(),
        )
    }

    fn freeze(self, home: &Path, draft: &Draft, launches: Launches) -> Result<Offer, Error> {
        let preview = Preview::with_sources(
            draft,
            home,
            launches,
            process::search_path(),
            |launch, settings| {
                if self.file.attachments.is_empty() {
                    return Ok((Frozen::default(), None));
                }

                let private = launch.private_dirs(home);
                let root = Root::open(
                    &self.directory,
                    Some(&self.root.identity()?),
                    &private.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
                )
                .map_err(|_| unavailable())?;
                let snapshot = Snapshot::capture(
                    &root,
                    self.document.as_deref(),
                    self.file.attachments,
                    settings,
                )?;
                Ok((snapshot.project(), Some(snapshot)))
            },
        )?;

        let mut offer = Offer::new(preview)?;

        if let Some(seconds) = self.file.planning_seconds {
            super::settings::check_limit(seconds, offer.ceiling)?;
            offer.preview.inputs.seconds = seconds;
        }

        Ok(offer)
    }
}

/// Read-only offer. Dropping it discards the only submission capability.
pub struct Offer {
    preview: Preview,
    ceiling: u64,
}

impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Offer").finish_non_exhaustive()
    }
}

impl Offer {
    fn new(preview: Preview) -> Result<Self, Error> {
        // Include escaping, launch settings and the search path. Reserve
        // 1 KiB for the grant and field names. Admission checks the exact job.
        let size = serde_json::to_vec(&(
            &preview.inputs,
            &preview.standing,
            &preview.launch,
            &preview.path,
            &preview.excerpts,
        ))?
        .len();

        if size + 1024 > MAX_SUBMISSION {
            return Err(invalid("the complete planning submission exceeds 128 KiB"));
        }

        let ceiling = preview.inputs.seconds;
        Ok(Self { preview, ceiling })
    }

    pub fn disclosure(&self) -> Disclosure<'_> {
        let i = &self.preview.inputs;
        Disclosure {
            id: &i.id,
            draft: &i.draft_id,
            revision: i.revision,
            brief: &i.brief,
            calls: i.calls,
            seconds: i.seconds,
            agents: i.settings().disclosure(Need::Both, &self.preview.costs),
            snapshot: i.attachments.as_ref(),
            eligible: &self.preview.excerpts,
        }
    }

    /// Call only after explicit consent to this disclosure. The existing
    /// owner checks the revision, grant, settings and evidence in one write.
    pub fn submit(self, reviewed_id: &str, cancel: &AtomicBool) -> Result<(), Error> {
        if self.preview.inputs.id != reviewed_id {
            return Err(invalid("the planning offer changed. Preview again"));
        }

        service::plan(Task::Propose(Box::new(self.preview.grant()?)), cancel)
    }
}

#[derive(Debug)]
pub struct Disclosure<'a> {
    pub id: &'a str,
    pub draft: &'a str,
    pub revision: i64,
    pub brief: &'a str,
    pub calls: usize,
    pub seconds: u64,
    pub agents: String,
    pub snapshot: Option<&'a Snapshot>,
    eligible: &'a [Excerpt],
}

impl Disclosure<'_> {
    /// Only these labels go to the selector. A selected label supplies its
    /// full text to the planner and, on a proposal, the methodology reviewer.
    pub fn eligible(&self) -> impl Iterator<Item = PlanningText<'_>> {
        self.eligible.iter().map(|x| PlanningText {
            id: &x.source.id,
            path: &x.source.path,
            first: x.source.first,
            last: x.source.last,
            text: &x.text,
        })
    }
}

#[derive(Debug)]
pub struct PlanningText<'a> {
    pub id: &'a str,
    pub path: &'a str,
    pub first: usize,
    pub last: usize,
    pub text: &'a str,
}

impl History {
    /// Decoding the record already checked every retained body, its purpose,
    /// recipients and projection. Display metadata only, even for local use.
    pub(in crate::experiment) fn attachments(&self, pin: Option<&str>) -> Result<String, Error> {
        let snapshot = self.record.inputs.attachments.as_ref();
        let sha = snapshot.map(Snapshot::manifest_sha256);

        if pin.is_some() && sha != pin {
            return Err(invalid(
                "attachment manifest SHA-256 does not match this request",
            ));
        }

        Ok(serde_json::to_string_pretty(&serde_json::json!({
            "request_id": self.record.inputs.id,
            "manifest_sha256": sha,
            "attachments": snapshot.map(Snapshot::manifest).unwrap_or_default(),
        }))?)
    }
}

/// Verify from the private journal alone. A file-free proposal has no
/// attachment snapshot. Missing or damaged evidence is an error.
pub fn verify(id: &str) -> Result<Option<Snapshot>, Error> {
    Ok(History::by_id(&service::home_path()?, id)?
        .record
        .inputs
        .attachments)
}

fn unavailable() -> Error {
    invalid("cannot safely open the question or its original directory")
}

#[cfg(test)]
mod tests;
