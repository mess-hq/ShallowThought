//! A settings visit owns a snapshot of the private catalogue. The only
//! question state it needs is the names reserved by existing assignments.

mod change;
mod version;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;

use super::{Cursor, Drafts, Error, Setup, service, stale};
use crate::experiment::{
    definition::agents::{Need, Role, Status, Stored},
    escape::printable,
    process,
    worker::{Profile, Provider as Adapter},
};

pub use change::{Change, Difference, SaveError};
pub use version::VersionRead;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Provider {
    Codex,
    Claude,
}

impl Provider {
    const ALL: [Provider; 2] = [Self::Codex, Self::Claude];

    pub fn label(self) -> &'static str {
        self.adapter().info().label
    }

    fn adapter(self) -> Adapter {
        match self {
            Self::Codex => Adapter::Codex,
            Self::Claude => Adapter::Claude,
        }
    }

    fn examples(self) -> &'static [&'static str] {
        match self {
            Self::Codex => &["gpt-6.3-astra", "gpt-6.2-sol"],
            Self::Claude => &["claude-fable-5", "claude-sonnet-4-6", "claude-opus-4-6"],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    pub executable: String,
    pub version: String,
}

impl Program {
    fn install(&self, setup: &mut Setup, provider: Adapter) -> Result<(), Problem> {
        if !valid_path(&self.executable) {
            return Err(Problem::new(
                Field::Executable,
                "Choose a runnable file by its absolute path.",
            ));
        }

        setup
            .install(provider, &self.executable, &self.version)
            .map_err(|error| Problem::new(Field::Version, error))
    }
}

#[derive(Debug)]
pub struct Cli {
    pub provider: Provider,
    pub saved: Option<Program>,
    pub missing: bool,
    pub detected: Vec<String>,
    pub models: Vec<String>,
    pub affected: Vec<String>,
}

impl Cli {
    pub fn initial(&self) -> Program {
        if let Some(program) = &self.saved {
            return program.clone();
        }

        let mut program = Program::default();

        if let [only] = self.detected.as_slice() {
            program.executable.clone_from(only);
        }

        program
    }

    fn load(
        setup: &Setup,
        provider: Provider,
        path: &OsStr,
        found: &[(Adapter, String)],
        pinned: &BTreeMap<String, Profile>,
    ) -> Self {
        let adapter = provider.adapter();
        let status = setup.status(adapter, path);
        let saved = setup.declared(adapter).map(|cli| Program {
            executable: match &status {
                Status::Found { executable, .. } => executable.clone(),
                _ => cli.executable.clone(),
            },
            version: cli.cli_version.clone(),
        });
        let detected = found
            .iter()
            .filter(|(kind, file)| *kind == adapter && file.chars().all(printable))
            .map(|(_, file)| file.clone())
            .collect();
        let mut models = Vec::new();
        let mut affected = Vec::new();

        let shared = setup
            .names()
            .into_iter()
            .filter_map(|name| Some((setup.reach(&name), setup.profile(&name)?)));
        let overrides = pinned
            .iter()
            .map(|(name, profile)| (format!("{name} (this draft)"), profile));

        for (assignment, profile) in shared
            .chain(overrides)
            .filter(|(_, p)| p.provider == adapter)
        {
            affected.push(assignment);
            models.push(profile.model.clone());
        }

        models.extend(provider.examples().iter().copied().map(String::from));
        models.sort();
        models.dedup();

        Self {
            provider,
            saved,
            missing: matches!(status, Status::Missing { .. }),
            detected,
            models,
            affected,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub planner: Option<String>,
    /// None follows the planner. A name is always pinned, including the planner's name.
    pub reviewer: Option<String>,
}

impl Defaults {
    fn effective(setup: &Setup, path: &OsStr) -> Result<Self, Error> {
        let mut prefs = setup.preferences();
        prefs.resolve_single(Need::Both, path)?;
        Ok(Self {
            planner: prefs.selected.roles.planner,
            reviewer: setup.reviewer().map(str::to_owned),
        })
    }
}

/// A read of an unchanged version still binds the file that answered it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallationEdit {
    pub program: Option<Program>,
    pub probe: Option<VersionRead>,
}

impl InstallationEdit {
    fn apply(&self, setup: &mut Setup, provider: Provider) -> Result<(), Problem> {
        if let Some(program) = &self.program {
            program.install(setup, provider.adapter())?;
        }

        Ok(())
    }
}

/// Both installed tools may need repair for one pair of assignments.
/// The selected provider supplies the optional new planner model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub provider: Provider,
    pub installations: BTreeMap<Provider, InstallationEdit>,
    pub model: String,
    pub defaults: Defaults,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Executable,
    Version,
    Model,
    Defaults,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Problem {
    pub field: Field,
    message: String,
}

impl Problem {
    fn new(field: Field, message: impl ToString) -> Self {
        Self {
            field,
            message: message.to_string(),
        }
    }

    fn at_provider(self, provider: Provider, selected: Provider) -> Self {
        if provider == selected {
            return self;
        }

        Self::new(
            Field::Defaults,
            format!("Check {} under Providers. {self}", provider.label()),
        )
    }
}

pub struct AgentSettings {
    setup: Setup,
    pinned: BTreeMap<String, Profile>,
    path: OsString,
    pub defaults: Defaults,
    pub providers: [Cli; 2],
    pub profiles: Vec<(String, String)>,
}

impl fmt::Debug for AgentSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentSettings").finish_non_exhaustive()
    }
}

impl AgentSettings {
    pub fn open() -> Result<Self, Error> {
        Self::at(&service::home_path()?, process::search_path())
    }

    pub fn seconds(&self) -> u64 {
        self.setup.seconds()
    }

    /// Preview edits on a clone. Check `Change::blocker` before offering Save.
    pub fn prepare(&self, edit: &Edit) -> Result<Change, Problem> {
        let mut next = self.setup.clone();
        let provider = edit.provider.adapter();

        for (&kind, installation) in &edit.installations {
            installation
                .apply(&mut next, kind)
                .map_err(|e| e.at_provider(kind, edit.provider))?;
        }

        let mut planner = edit.defaults.planner.clone();

        if !edit.model.is_empty() {
            let profile = Profile {
                provider,
                model: edit.model.clone(),
                options: Default::default(),
            };
            let name = next
                .add(profile, &self.pinned)
                .map_err(|_| Problem::new(Field::Model, provider.info().model_help))?;
            planner.get_or_insert(name);
        } else if next.names().is_empty() {
            return Err(Problem::new(
                Field::Model,
                "Choose or enter an exact model ID.",
            ));
        }

        let defaults = |error| Problem::new(Field::Defaults, error);

        // Adding a second usable profile can end automatic single-profile
        // selection even when the operator chose the same planner as before.
        if planner != self.defaults.planner
            || planner.is_some()
                && next.planner().is_none()
                && planner
                    != Defaults::effective(&next, &self.path)
                        .map_err(defaults)?
                        .planner
        {
            next.choose(Role::Planner, planner.as_deref())
                .map_err(defaults)?;
        }

        if edit.defaults.reviewer != self.defaults.reviewer {
            next.choose(Role::Reviewer, edit.defaults.reviewer.as_deref())
                .map_err(defaults)?;
        }

        Change::check(next, &self.path, edit, &self.providers)
    }

    fn at(home: &Path, path: OsString) -> Result<Self, Error> {
        let setup = Setup::open(home)?;
        let found = Setup::discover(&path)?;
        let drafts = Drafts::new(home.into());

        let pinned = if let Some(cursor) = Cursor::load(&drafts)? {
            let db = drafts.history()?.ok_or_else(stale)?;
            Stored::read(&db, cursor.draft_id())?
                .selection
                .unwrap_or_default()
                .agents
        } else {
            BTreeMap::new()
        };

        let providers =
            Provider::ALL.map(|provider| Cli::load(&setup, provider, &path, &found, &pinned));

        Ok(Self {
            defaults: Defaults::effective(&setup, &path)?,
            profiles: profiles(&setup),
            setup,
            pinned,
            path,
            providers,
        })
    }
}

fn profiles(setup: &Setup) -> Vec<(String, String)> {
    setup
        .names()
        .into_iter()
        .filter_map(|name| {
            let assignment = setup.profile(&name)?.describe();
            Some((name, assignment))
        })
        .collect()
}

fn valid_path(path: &str) -> bool {
    path.chars().all(printable) && Setup::runnable(path)
}

#[cfg(test)]
mod tests;
