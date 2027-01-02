//! A grant names each recipient. Login directories and the search path
//! travel only in the transient submission. Replay uses the saved bindings.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{Error, hash, invalid, journal, sha256};
use crate::experiment::{
    definition::agents::{Cost, DraftSettings, Need, Role, Seat, profile_name},
    escape::diagnostic,
    process,
    worker::{Launch, Runtime},
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Launches {
    pub primary: Box<Launch>,
    pub reviewer: Option<Box<Launch>>,
}

impl Launches {
    pub fn prepare(home: &Path, draft: &str, need: Need) -> Result<Self, Error> {
        let path = process::search_path();
        let preview = DraftSettings::preview(home, &journal::open(home)?, draft, need, &path)?;
        let launch = |role| preview.preferences.launch(role, &path).map(Box::new);
        Ok(Self {
            primary: launch(need.first())?,
            reviewer: (need == Need::Both)
                .then(|| launch(Role::Reviewer))
                .transpose()?,
        })
    }

    pub fn reviewer(&self) -> Result<&Launch, Error> {
        self.reviewer.as_deref().ok_or_else(changed)
    }

    pub fn private_dirs(&self, home: &Path) -> Vec<PathBuf> {
        let mut dirs = vec![home.to_owned()];
        dirs.extend(self.primary.private_dirs());

        if let Some(reviewer) = &self.reviewer {
            dirs.extend(reviewer.private_dirs());
        }

        dirs
    }

    #[cfg(test)]
    pub fn fixture(primary: Box<Launch>, need: Need) -> Self {
        Self {
            reviewer: (need == Need::Both).then(|| primary.clone()),
            primary,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recipient {
    pub profile: String,
    pub runtime: Runtime,
    pub launch_sha256: String,
}

impl Recipient {
    pub fn bind<'a>(
        preview: &'a DraftSettings,
        seat: impl Into<Seat<'a>>,
        launch: &Launch,
        path: &OsStr,
    ) -> Result<Self, Error> {
        let (name, op, executable) = preview.preferences.operator(seat, path)?;
        let runtime = op.runtime().map_err(invalid)?;

        if runtime.policy().is_none() || !launch.matches(&runtime, preview.preferences.seconds()) {
            return Err(changed());
        }

        Ok(Self {
            profile: name.into(),
            runtime,
            launch_sha256: hash(&(
                launch,
                executable,
                path.as_bytes(),
                preview.revision(),
                &preview.preferences.selected,
            ))?,
        })
    }

    pub fn valid(&self) -> bool {
        profile_name(&self.profile)
            && self.runtime.policy().is_some()
            && self.runtime.valid()
            && sha256(&self.launch_sha256)
    }

    fn settings(self, seconds: u64, environment_sha256: String) -> Settings {
        Settings {
            profile: self.profile,
            runtime: self.runtime,
            launch_sha256: self.launch_sha256,
            seconds,
            environment_sha256,
            reviewer: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub runtime: Runtime,
    pub seconds: u64,
    pub environment_sha256: String,
    pub launch_sha256: String,
    // Only pinned v1 history predates named profiles.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<Recipient>,
}

impl Settings {
    /// The launch binding retains the operator ceiling even when the
    /// question requests less time. Every stage uses the shorter deadline.
    pub fn limited(mut self, seconds: u64) -> Result<Self, Error> {
        check_limit(seconds, self.seconds)?;
        self.seconds = seconds;
        Ok(self)
    }

    pub fn bind(
        preview: &DraftSettings,
        need: Need,
        launches: &Launches,
        path: &OsStr,
    ) -> Result<Self, Error> {
        if (need == Need::Both) != launches.reviewer.is_some() {
            return Err(changed());
        }

        let mut settings = Self::single(preview, need.first(), &launches.primary, path)?;
        settings.reviewer = launches
            .reviewer
            .as_ref()
            .map(|launch| Recipient::bind(preview, Role::Reviewer, launch, path))
            .transpose()?;
        Ok(settings)
    }

    pub fn single<'a>(
        preview: &'a DraftSettings,
        role: impl Into<Seat<'a>>,
        launch: &Launch,
        path: &OsStr,
    ) -> Result<Self, Error> {
        process::search_dirs(path).map_err(|_| changed())?;
        Ok(Recipient::bind(preview, role, launch, path)?.settings(
            preview.preferences.seconds(),
            preview.preferences.digest().into(),
        ))
    }

    /// A child can spend only the review part of the parent's disclosure.
    pub fn review_only(&self) -> Option<Self> {
        Some(
            self.reviewer
                .clone()?
                .settings(self.seconds, self.environment_sha256.clone()),
        )
    }

    pub fn consistent(&self, need: Need, legacy: bool) -> bool {
        let bound = if legacy {
            self.profile.is_empty() && self.reviewer.is_none() && self.runtime.legacy_planner()
        } else {
            profile_name(&self.profile)
                && self.runtime.policy().is_some()
                && self.runtime.valid()
                && (need == Need::Both) == self.reviewer.is_some()
                && self.reviewer.as_ref().is_none_or(|r| {
                    r.valid() && (self.profile != r.profile || self.runtime == r.runtime)
                })
        };

        bound && sha256(&self.launch_sha256) && sha256(&self.environment_sha256) && self.seconds > 0
    }

    pub fn assignments(&self, need: Need) -> String {
        if self.profile.is_empty() {
            return diagnostic(&self.runtime.description(), 160);
        }

        self.recipients(need)
            .into_iter()
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn recipients(&self, need: Need) -> Vec<(&str, String)> {
        let first = describe(need.first(), &self.profile, &self.runtime);
        let mut lines = vec![(self.profile.as_str(), first)];

        if let Some(reviewer) = &self.reviewer {
            lines.push((
                &reviewer.profile,
                describe(Role::Reviewer, &reviewer.profile, &reviewer.runtime),
            ));
        }

        lines
    }

    /// A preview adds the operator's own rating. The record never holds
    /// it, so a later reading cannot present it as an observation.
    pub fn disclosure(&self, need: Need, costs: &BTreeMap<String, Cost>) -> String {
        let mut lines: Vec<_> = self
            .recipients(need)
            .into_iter()
            .map(|(name, line)| {
                let cost = costs.get(name).copied().unwrap_or_default();
                format!("{line} · cost rating {}", cost.name())
            })
            .collect();
        let checks = std::iter::once(&self.runtime)
            .chain(self.reviewer.iter().map(|r| &r.runtime))
            .filter_map(|runtime| runtime.policy()?.disclosure());

        for check in checks {
            if !lines.iter().any(|line| line == check) {
                lines.push(check.into());
            }
        }

        lines.join("\n")
    }
}

/// The owner keeps the complete, original grant across phases. Never
/// resolve a different launch when a file or draft changes mid-operation.
pub(super) struct Binding {
    pub home: PathBuf,
    pub draft: String,
    pub need: Need,
    pub approved: Settings,
}

impl Binding {
    pub fn recheck(&self, launch: &Launches, path: &OsStr) -> Result<(), Error> {
        self.check(&journal::open(&self.home)?, launch, path)
    }

    /// The same comparison inside a caller's transaction.
    pub fn check(&self, db: &Connection, launch: &Launches, path: &OsStr) -> Result<(), Error> {
        let preview = DraftSettings::load(&self.home, db, &self.draft)?;

        let current = Settings::bind(&preview, self.need, launch, path)?;

        if current.limited(self.approved.seconds)? != self.approved {
            return Err(changed());
        }

        Ok(())
    }
}

fn describe(role: Role, profile: &str, runtime: &Runtime) -> String {
    format!("{:<21} {profile} · {}", role.label(), runtime.description())
}

pub(super) fn check_limit(seconds: u64, ceiling: u64) -> Result<(), Error> {
    if !(1..=ceiling).contains(&seconds) {
        return Err(invalid(&format!(
            "request 1–{ceiling} planning_seconds or omit the field"
        )));
    }

    Ok(())
}

pub(super) fn unbound() -> Error {
    invalid(
        "cannot verify a grant without named agent profiles. Preserve the private home and use the build that wrote it",
    )
}

fn changed() -> Error {
    invalid("settings or preview changed. Request a fresh preview")
}
