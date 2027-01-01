//! Commit exactly the catalogue the person inspected. A second snapshot
//! explains a refusal but never becomes the basis for an automatic retry.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::time::Duration;
use std::{fmt, io};

use super::{
    Cli, Defaults, Edit, Error, Field, InstallationEdit, Problem, Provider, Setup, profiles,
};
use crate::experiment::escape::diagnostic;

const LOCK_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub struct Difference {
    pub setting: String,
    pub edit: String,
    pub disk: String,
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("Settings are busy. Your edits are still here. Try saving again.")]
    Busy,
    #[error("Settings changed on disk.")]
    Conflict(Vec<Difference>),
    #[error("Settings were not saved. {0}")]
    Unavailable(#[from] Error),
}

pub struct Change {
    candidate: Setup,
    path: OsString,
    programs: [Option<(String, String)>; 2],
    blocker: Option<String>,
    pub defaults: Defaults,
    pub profiles: Vec<(String, String)>,
    pub changes: Vec<String>,
}

impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Change").finish_non_exhaustive()
    }
}

impl Change {
    pub(super) fn check(
        candidate: Setup,
        path: &OsStr,
        edit: &Edit,
        providers: &[Cli; 2],
    ) -> Result<Self, Problem> {
        let programs = resolved(&candidate, path);

        for (cli, found) in providers.iter().zip(&programs) {
            let update = edit.installations.get(&cli.provider);
            verify_program(cli, update, found.as_ref())
                .map_err(|e| e.at_provider(cli.provider, edit.provider))?;
        }

        Ok(Self {
            blocker: candidate.blocker(path),
            defaults: Defaults::effective(&candidate, path)
                .map_err(|e| Problem::new(Field::Defaults, e))?,
            profiles: profiles(&candidate),
            changes: candidate.changes(),
            programs,
            path: path.into(),
            candidate,
        })
    }

    /// A new profile can repair either assignment, even if the other
    /// assignment still prevents saving this preview.
    pub fn blocker(&self) -> Option<&str> {
        self.blocker.as_deref()
    }

    /// Setup still owns the write-time comparison, lock and atomic publish.
    pub fn save(&self) -> Result<bool, SaveError> {
        let check = || self.check_installations();
        let blocked = self
            .blocker
            .clone()
            .or_else(|| self.candidate.blocker(&self.path));
        let ready = blocked.map_or_else(check, |reason| Err(Error::Invalid(reason)));
        ready
            .and_then(|()| self.candidate.save_checked(Some(LOCK_WAIT), check))
            .map_err(|reason| refusal(&self.candidate, reason))
    }

    fn check_installations(&self) -> Result<(), Error> {
        if self.programs != resolved(&self.candidate, &self.path) {
            return Err(Error::Invalid(
                "An installation changed. Check the executable again.".into(),
            ));
        }

        Ok(())
    }
}

// Removing the first PATH hit cannot silently select a different file for
// a bare command. Only a deliberate change can replace the displayed path.
fn verify_program(
    cli: &Cli,
    update: Option<&InstallationEdit>,
    found: Option<&(String, String)>,
) -> Result<(), Problem> {
    let replacement = update.and_then(|edit| edit.program.as_ref());
    let expected = replacement.or(cli.saved.as_ref().filter(|_| !cli.missing));

    if expected.map(|p| &p.executable) != found.map(|(path, _)| path) {
        return Err(Problem::new(
            Field::Executable,
            format!(
                "{} installation changed. Reopen Settings or select it again.",
                cli.provider.label()
            ),
        ));
    }

    if let Some(probe) = update.and_then(|edit| edit.probe.as_ref())
        && found != Some(&probe.program)
    {
        return Err(Problem::new(
            Field::Version,
            "The executable changed. Read or enter its version again.",
        ));
    }

    Ok(())
}

fn refusal(candidate: &Setup, reason: Error) -> SaveError {
    // A contending writer may still be editing. Compare with disk on the
    // next explicit Save, once this attempt has given the form back.
    if let Error::Io(error) = &reason
        && error.kind() == io::ErrorKind::WouldBlock
    {
        return SaveError::Busy;
    }

    let Some(home) = candidate.file().parent() else {
        return reason.into();
    };

    match Setup::open(home) {
        Ok(current) if !candidate.same_source(&current) => {
            SaveError::Conflict(differences(candidate, &current))
        }
        Ok(_) => reason.into(),
        Err(unreadable) => unreadable.into(),
    }
}

fn resolved(setup: &Setup, path: &OsStr) -> [Option<(String, String)>; 2] {
    Provider::ALL.map(|provider| {
        let (program, identity) = setup.declared(provider.adapter())?.resolve(path)?;
        Some((program.executable, identity))
    })
}

fn differences(edit: &Setup, disk: &Setup) -> Vec<Difference> {
    let mut rows = Vec::new();

    let mut compare = |setting: &str, a: &str, b: &str| {
        if a != b {
            rows.push(Difference {
                setting: setting.into(),
                edit: a.into(),
                disk: b.into(),
            });
        }
    };

    compare(
        "Planner",
        edit.planner().unwrap_or("Automatic"),
        disk.planner().unwrap_or("Automatic"),
    );
    compare(
        "Methodology reviewer",
        edit.reviewer().unwrap_or("Follow planner"),
        disk.reviewer().unwrap_or("Follow planner"),
    );
    compare(
        "Time limit",
        &format!("{} s", edit.seconds()),
        &format!("{} s", disk.seconds()),
    );
    compare(
        "Campaign worker",
        edit.worker().unwrap_or("None"),
        disk.worker().unwrap_or("None"),
    );
    compare(
        "Active pool",
        edit.active_pool().unwrap_or("None"),
        disk.active_pool().unwrap_or("None"),
    );

    let local = catalogue(edit);
    let current = catalogue(disk);

    for key in local
        .keys()
        .chain(current.keys().filter(|key| !local.contains_key(*key)))
    {
        compare(
            key,
            local.get(key).map_or("None", String::as_str),
            current.get(key).map_or("None", String::as_str),
        );
    }

    if rows.is_empty() {
        rows.push(Difference {
            setting: "File contents".into(),
            edit: "Based on the earlier file".into(),
            disk: "Other settings, comments or formatting changed".into(),
        });
    }

    rows
}

fn catalogue(setup: &Setup) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();

    for provider in Provider::ALL {
        if let Some(cli) = setup.declared(provider.adapter()) {
            entries.insert(
                format!("{} executable", provider.label()),
                diagnostic(&cli.executable, 4096),
            );
            entries.insert(
                format!("{} version", provider.label()),
                cli.cli_version.clone(),
            );
        }
    }

    for name in setup.names() {
        entries.insert(format!("Agent {name}"), setup.describe(&name));
    }

    for (name, pool) in setup.pools() {
        entries.insert(format!("Pool {name}"), pool.describe());
    }

    entries
}
