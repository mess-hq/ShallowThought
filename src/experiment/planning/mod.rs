//! Planning has its own grant, worker messages and private history. Nothing
//! here yields a campaign, an executable plan or authority to evaluate code.

mod contract;
mod dispatch;
#[cfg(test)]
pub(super) mod fixture;
mod head;
mod history;
mod inventory;
mod journal;
mod record;
mod render;
pub(super) mod review;

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    Error,
    bundle::digest,
    definition, process,
    session::{Brief, Draft, Drafts, Origin, drafts::draft_id},
    store,
    worker::{Launch, Runtime},
};
use inventory::{Excerpt, Frozen, Inventory};
use review::Standing;

pub(super) use dispatch::Active;
pub(crate) use dispatch::Task;
pub(super) use head::track;
pub(super) use history::History;
pub(super) use journal::{Hold, held, idle, migrate, reconcile, settle};

const GRANT: &str = "codex-planning-v2";
const ORIGINAL_GRANT: &str = "codex-planning-v1";
const CONFIGURE: &str = "For planning, select worker = \"codex\" and a [codex] table with executable, cli_version, model and sandbox = \"read-only\" in private environment.toml. The draft is safe";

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
}

impl Inputs {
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
            && (!self.inventory.inspected || self.directory.is_some())
            && match &self.origin {
                Origin::Typed => true,
                Origin::File { sha256: hash, .. } => sha256(hash),
            }
            && digest(self.brief.as_bytes()) == self.brief_sha256
            && self.inventory.consistent()
            && hash(&self.inventory).is_ok_and(|h| h == self.snapshot_sha256)
            && matches!(self.runtime, Runtime::Codex { .. })
            && sha256(&self.environment_sha256)
            && sha256(&self.launch_sha256)
            && self.seconds >= 1
            && (author_calls(&self.inventory)..=calls(&self.inventory)).contains(&self.calls)
    }

    /// Today's policy for a new request. The owner applies it once, before
    /// acceptance, and never again to what it has already saved.
    fn admissible(&self) -> bool {
        Brief::frozen(&self.brief).is_ok()
            && self.inventory.admissible()
            && self.runtime.valid()
            && self.seconds <= process::BUDGET.as_secs()
    }

    fn model(&self) -> &str {
        self.runtime.live().map_or("unknown", |r| r.model)
    }
}

/// Same private selection and ceiling for planning and review. Resolve it
/// independently at preview and admission, never during historical replay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    runtime: Runtime,
    seconds: u64,
    environment_sha256: String,
    launch_sha256: String,
}

impl Settings {
    fn check(home: &Path, launch: &Launch, path: &OsStr) -> Result<Self, Error> {
        let (runtime, seconds, environment_sha256) =
            definition::planning_settings(home).map_err(|_| invalid(CONFIGURE))?;

        if !launch.matches(&runtime, seconds) || process::search_dirs(path).is_err() {
            return Err(invalid(
                "settings or preview changed. Request a fresh preview",
            ));
        }

        Ok(Self {
            runtime,
            seconds,
            environment_sha256,
            launch_sha256: hash(&(launch, path.as_bytes()))?,
        })
    }
}

/// Exists only until consent. Never stage unselected content on disk.
pub(super) struct Preview {
    inputs: Inputs,
    standing: Standing,
    launch: Box<Launch>,
    path: Vec<u8>,
    excerpts: Vec<Excerpt>,
}

impl Preview {
    pub fn prepare(draft: &Draft, home: &Path, inspect: bool) -> Result<Self, Error> {
        let launch = definition::planning_launch(home).map_err(|_| invalid(CONFIGURE))?;
        Self::freeze(draft, home, inspect, launch, process::search_path())
    }

    fn freeze(
        draft: &Draft,
        home: &Path,
        inspect: bool,
        launch: Box<Launch>,
        path: OsString,
    ) -> Result<Self, Error> {
        let settings = Settings::check(home, &launch, &path)?;

        let frozen = if inspect {
            let directory = draft
                .directory
                .as_deref()
                .ok_or_else(|| invalid("no original directory"))?;
            Frozen::read(
                Path::new(directory),
                draft.directory_id.as_deref(),
                &[home, launch.login_home()],
            )?
        } else {
            Frozen::default()
        };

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
        })
    }

    /// The approval that this request would retire on admission.
    pub fn standing(&self) -> &Standing {
        &self.standing
    }

    pub fn grant(self) -> Result<Submission, Error> {
        Ok(Submission {
            grant: Grant {
                name: GRANT.into(),
                inputs_sha256: hash(&self.inputs)?,
            },
            inputs: self.inputs,
            standing: self.standing,
            launch: self.launch,
            path: self.path,
            excerpts: self.excerpts,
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
            ORIGINAL_GRANT => author_calls(&inputs.inventory),
            GRANT => calls(&inputs.inventory),
            _ => return false,
        };

        inputs.calls == expected && hash(inputs).is_ok_and(|h| self.inputs_sha256 == h)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    inputs: Inputs,
    /// Checked once at admission. The v1 record and its grant leave it out.
    standing: Standing,
    launch: Box<Launch>,
    path: Vec<u8>,
    excerpts: Vec<Excerpt>,
    grant: Grant,
}

impl Submission {
    pub(super) fn id(&self) -> &str {
        &self.inputs.id
    }

    fn check(&self, home: &Path) -> Result<(), Error> {
        let input = &self.inputs;
        let settings = Settings::check(home, &self.launch, OsStr::from_bytes(&self.path))?;

        if !input.consistent()
            || !input.admissible()
            || self.grant.name != GRANT
            || !self.grant.check(input)
            || input.environment_sha256 != settings.environment_sha256
            || input.runtime != settings.runtime
            || input.seconds != settings.seconds
            || input.launch_sha256 != settings.launch_sha256
            || !input.inventory.check(&self.excerpts)
        {
            return Err(invalid(
                "planning settings or preview changed. Request a fresh preview",
            ));
        }

        Ok(())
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
