//! Planning has its own grant, worker messages and private history. Nothing
//! here yields a campaign, an executable plan or authority to evaluate code.

mod contract;
pub(super) mod desktop;
mod dispatch;
#[cfg(test)]
pub(super) mod fixture;
mod head;
mod history;
mod hold;
mod inventory;
mod journal;
pub mod questions;
mod record;
mod render;
pub(super) mod review;
mod settings;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    Error,
    bundle::digest,
    definition::agents::{Cost, DraftSettings, Need},
    process,
    session::{Brief, Draft, Drafts, Origin, drafts::draft_id},
    store,
    worker::Runtime,
};
use inventory::{Excerpt, Frozen, Inventory};
use review::Standing;
use settings::{Launches, Recipient, Settings};

pub(super) use dispatch::Active;
pub(crate) use dispatch::Task;
pub(super) use head::first as first_request;
pub(super) use head::track;
pub(super) use history::History;
pub(super) use hold::{Hold, experiment_busy, kind, request_id};
pub(super) use journal::{held, idle, migrate, reconcile, settle};

const GRANT: &str = "planning-v2";
const ATTACHED_GRANT: &str = "planning-v3";
const ORIGINAL_GRANT: &str = "codex-planning-v1";

/// The client and the owner check the same immutable identity. Paths for
/// the provider, its login and the search list stay out of the journal.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    id: String,
    number: i64,
    draft_id: String,
    revision: i64,
    directory: Option<String>,
    directory_id: Option<String>,
    origin: Origin,
    brief: String,
    brief_sha256: String,
    inventory: Inventory,
    snapshot_sha256: String,
    runtime: Runtime,
    environment_sha256: String,
    launch_sha256: String,
    seconds: u64,
    calls: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewer: Option<Recipient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachments: Option<questions::Snapshot>,
}

impl Inputs {
    fn record_version(&self) -> u32 {
        if self.attachments.is_some() { 3 } else { 2 }
    }

    fn grant_name(&self) -> &'static str {
        if self.attachments.is_some() {
            ATTACHED_GRANT
        } else {
            GRANT
        }
    }

    fn matches(&self, draft: &Draft) -> bool {
        self.draft_id == draft.id
            && self.revision == draft.revision
            && self.directory == draft.directory
            && self.directory_id == draft.directory_id
            && self.origin == draft.origin
            && draft
                .brief
                .definition()
                .as_ref()
                .is_ok_and(|s| s == &self.brief)
    }

    /// What a saved record must satisfy to be read back. It holds no limit
    /// or filter that admission policy may change later.
    fn consistent(&self) -> bool {
        self.id
            .strip_prefix("proposal-")
            .is_some_and(|s| hex(s, 32))
            && self.number > 0
            && draft_id(&self.draft_id).is_some()
            && self.revision > 0
            && self
                .directory
                .as_ref()
                .is_none_or(|p| Path::new(p).is_absolute())
            && self.directory_id.as_deref().is_none_or(|id| hex(id, 32))
            && match &self.attachments {
                None => !self.inventory.inspected || self.directory.is_some(),
                Some(snapshot) => {
                    self.directory.is_none()
                        && self.directory_id.is_none()
                        && snapshot.consistent(&self.settings(), &self.inventory)
                }
            }
            && match &self.origin {
                Origin::Typed => true,
                Origin::File { sha256: hash, .. } => sha256(hash),
            }
            && digest(self.brief.as_bytes()) == self.brief_sha256
            && self.inventory.consistent()
            && hash(&self.inventory).is_ok_and(|h| h == self.snapshot_sha256)
            && self.seconds > 0
            && (author_calls(&self.inventory)..=calls(&self.inventory)).contains(&self.calls)
    }

    /// Today's policy for a new request. The owner applies it once, before
    /// acceptance, and never again to what it has already saved.
    fn admissible(&self) -> bool {
        Brief::frozen(&self.brief).is_ok()
            && self.inventory.admissible()
            && self
                .attachments
                .as_ref()
                .is_none_or(questions::Snapshot::admissible)
            && self.runtime.valid()
            && self.seconds <= process::BUDGET.as_secs()
    }

    fn settings(&self) -> Settings {
        Settings {
            runtime: self.runtime.clone(),
            seconds: self.seconds,
            environment_sha256: self.environment_sha256.clone(),
            launch_sha256: self.launch_sha256.clone(),
            profile: self.profile.clone(),
            reviewer: self.reviewer.clone(),
        }
    }

    fn model(&self) -> &str {
        self.runtime.live().map_or("unknown", |r| r.model)
    }
}

/// Exists only until consent. Never stage preview content on disk.
pub(super) struct Preview {
    inputs: Inputs,
    standing: Standing,
    launch: Launches,
    path: Vec<u8>,
    excerpts: Vec<Excerpt>,
    costs: BTreeMap<String, Cost>,
}

impl Preview {
    pub fn prepare(draft: &Draft, home: &Path, inspect: bool) -> Result<Self, Error> {
        let launch = Launches::prepare(home, &draft.id, Need::Both)?;
        Self::freeze(draft, home, inspect, launch, process::search_path())
    }

    fn freeze(
        draft: &Draft,
        home: &Path,
        inspect: bool,
        launch: Launches,
        path: OsString,
    ) -> Result<Self, Error> {
        Self::with_sources(draft, home, launch, path, |launch, _| {
            if !inspect {
                return Ok((Frozen::default(), None));
            }

            let directory = draft
                .directory
                .as_deref()
                .ok_or_else(|| invalid("no original directory"))?;
            let dirs = launch.private_dirs(home);
            let frozen = Frozen::read(
                Path::new(directory),
                draft.directory_id.as_deref(),
                &dirs.iter().map(|p| p.as_path()).collect::<Vec<_>>(),
            )?;
            Ok((frozen, None))
        })
    }

    fn with_sources(
        draft: &Draft,
        home: &Path,
        launch: Launches,
        path: OsString,
        read: impl FnOnce(&Launches, &Settings) -> Result<(Frozen, Option<questions::Snapshot>), Error>,
    ) -> Result<Self, Error> {
        let assigned =
            DraftSettings::preview(home, &journal::open(home)?, &draft.id, Need::Both, &path)?;
        let settings = Settings::bind(&assigned, Need::Both, &launch, &path)?;

        let (frozen, attachments) = read(&launch, &settings)?;

        // One snapshot supplies the number and the approval on display.
        let mut db = journal::open(home)?;
        let db = db.transaction()?;
        let standing = Standing::read(&db, &draft.id)?;
        let brief = draft.brief.definition()?;
        let inputs = Inputs {
            id: format!("proposal-{}", store::random_id(&db)?),
            number: head::next(&db, &draft.id)?,
            draft_id: draft.id.clone(),
            revision: draft.revision,
            directory: draft.directory.clone(),
            directory_id: draft.directory_id.clone(),
            origin: draft.origin.clone(),
            brief_sha256: digest(brief.as_bytes()),
            brief,
            snapshot_sha256: hash(&frozen.inventory)?,
            calls: calls(&frozen.inventory),
            inventory: frozen.inventory,
            runtime: settings.runtime,
            profile: settings.profile,
            reviewer: settings.reviewer,
            attachments,
            environment_sha256: settings.environment_sha256,
            launch_sha256: settings.launch_sha256,
            seconds: settings.seconds,
        };
        Ok(Self {
            inputs,
            standing,
            launch,
            path: path.into_vec(),
            excerpts: frozen.excerpts,
            costs: assigned.preferences.costs(),
        })
    }

    pub fn grant(self) -> Result<Submission, Error> {
        Ok(Submission {
            grant: Grant {
                name: self.inputs.grant_name().into(),
                inputs_sha256: hash(&self.inputs)?,
            },
            inputs: self.inputs,
            standing: self.standing,
            launch: self.launch,
            path: self.path,
            excerpts: self.excerpts,
            reviewed_sha256: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    name: String,
    inputs_sha256: String,
}

impl Grant {
    fn check(&self, inputs: &Inputs) -> bool {
        let expected = match self.name.as_str() {
            ORIGINAL_GRANT if inputs.attachments.is_none() => author_calls(&inputs.inventory),
            name if name == inputs.grant_name() => calls(&inputs.inventory),
            _ => return false,
        };

        inputs
            .settings()
            .consistent(Need::Both, self.name == ORIGINAL_GRANT)
            && inputs.calls == expected
            && hash(inputs).is_ok_and(|h| self.inputs_sha256 == h)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    inputs: Inputs,
    /// Checked once at admission. The v1 record and its grant leave it out.
    standing: Standing,
    launch: Launches,
    path: Vec<u8>,
    excerpts: Vec<Excerpt>,
    /// A separate client re-opened a local file preview. Consumed by the
    /// owner in the admission transaction. Never stored as a grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_sha256: Option<String>,
    grant: Grant,
}

impl Submission {
    pub(super) fn id(&self) -> &str {
        &self.inputs.id
    }

    fn check(&self, home: &Path, db: &rusqlite::Connection) -> Result<(), Error> {
        let input = &self.inputs;
        let preview =
            DraftSettings::confirmed(home, db, &input.draft_id, Need::Both, &input.profile)?;
        let settings = Settings::bind(
            &preview,
            Need::Both,
            &self.launch,
            OsStr::from_bytes(&self.path),
        )?;

        let settings = match input.origin {
            Origin::File { path: None, .. } => settings.limited(input.seconds)?,
            _ => settings,
        };

        if !input.consistent()
            || !input.admissible()
            || self.grant.name != input.grant_name()
            || (input.attachments.is_some()
                && serde_json::to_vec(self)?.len() > questions::MAX_SUBMISSION)
            || !self.grant.check(input)
            || input.settings() != settings
            || !input.inventory.check(&self.excerpts)
        {
            return Err(invalid(
                "planning settings or preview changed. Request a fresh preview",
            ));
        }

        questions::consume(db, self)?;
        preview.pin(db)
    }
}

fn calls(inventory: &Inventory) -> usize {
    author_calls(inventory) + 1
}

fn author_calls(inventory: &Inventory) -> usize {
    if inventory.entries.is_empty() { 1 } else { 2 }
}

fn hash(value: &impl Serialize) -> Result<String, Error> {
    Ok(digest(&serde_json::to_vec(value)?))
}

fn sha256(value: &str) -> bool {
    hex(value, 64)
}

fn hex(value: &str, size: usize) -> bool {
    value.len() == size
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn invalid(reason: &str) -> Error {
    Error::Invalid(reason.into())
}

#[cfg(test)]
mod tests;
