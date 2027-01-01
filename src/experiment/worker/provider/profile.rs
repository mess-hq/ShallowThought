//! The portable half of an agent and the operator-only half of its CLI.
//! Binding them is the only way a named profile can yield a launch.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Access, AtFlags, CWD, accessat};
use serde::{Deserialize, Serialize};

use super::{Operator, Options, Provider, Setting, claude, codex, executable};
use crate::experiment::process;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Installation {
    pub executable: String,
    pub cli_version: String,
    pub sandbox: Option<String>,
}

impl Installation {
    /// What a person declares about a CLI. The enforced settings follow
    /// from its adapter, so nobody has to know or type them.
    pub fn declared(provider: Provider, executable: &str, cli_version: &str) -> Self {
        Self {
            executable: executable.into(),
            cli_version: cli_version.into(),
            sandbox: provider.info().sandbox.map(str::to_owned),
        }
    }

    /// Every installation of a CLI on PATH, in search order. Two links to
    /// one file count once. This reads metadata and executes nothing.
    pub fn candidates(name: &str, path: &OsStr) -> Vec<String> {
        let mut seen = BTreeSet::new();
        matches(name, path)
            .filter(|file| {
                file.metadata()
                    .is_ok_and(|m| seen.insert((m.dev(), m.ino())))
            })
            .filter_map(|file| file.to_str().map(str::to_owned))
            .collect()
    }

    /// Give the CLI an absolute command so losing the first PATH entry
    /// cannot run another installation. Bind changes to the file itself
    /// to the preview as well. Neither check executes the program.
    pub fn resolve(&self, path: &OsStr) -> Option<(Self, String)> {
        let file = Path::new(&self.executable);

        let program = if file.is_absolute() {
            runnable(file).then(|| file.to_owned())?
        } else {
            matches(&self.executable, path).next()?
        };

        let m = program.metadata().ok()?;
        let identity = format!(
            "{}:{}:{}:{}:{}",
            m.dev(),
            m.ino(),
            m.size(),
            m.ctime(),
            m.ctime_nsec()
        );
        let mut cli = self.clone();
        cli.executable = program.to_str()?.into();
        Some((cli, identity))
    }

    pub fn valid(&self, provider: Provider) -> bool {
        let info = provider.info();
        executable(&self.executable)
            && self.sandbox.as_deref() == info.sandbox
            && (info.installation)(self)
    }
}

fn runnable(file: &Path) -> bool {
    file.is_file() && accessat(CWD, file, Access::EXEC_OK, AtFlags::EACCESS).is_ok()
}

fn matches(name: &str, path: &OsStr) -> impl Iterator<Item = PathBuf> {
    process::search_dirs(path)
        .unwrap_or_default()
        .into_iter()
        .map(move |dir| dir.join(name))
        .filter(|file| runnable(file))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Profile {
    pub provider: Provider,
    pub model: String,
    #[serde(default, skip_serializing_if = "Options::empty")]
    pub options: Options,
}

impl Profile {
    /// Whether the adapter takes this model, with only the options that it
    /// declares and the values confirmed for that exact model.
    pub fn valid(&self) -> bool {
        let info = self.provider.info();
        let mut foreign = self.options;

        for setting in info.options {
            (setting.set)(&mut foreign, None);
        }

        (info.model)(&self.model) && foreign.empty() && self.unconfirmed().is_none()
    }

    /// Every later choice follows from the typed operator made here.
    pub fn bind(&self, cli: &Installation) -> Result<Operator, &'static str> {
        if !self.valid() || !cli.valid(self.provider) {
            return Err("check the profile model, supported options and private CLI settings");
        }

        Ok(match self.provider {
            Provider::Codex => Operator::Codex(codex::Operator::new(cli, self)),
            Provider::Claude => Operator::Claude(claude::Operator::new(cli, self)),
            #[cfg(test)]
            Provider::Echo => Operator::Echo(super::echo::Settings {
                model: self.model.clone(),
            }),
        })
    }

    /// The options that this exact model takes.
    pub fn settings(&self) -> impl Iterator<Item = &'static Setting> {
        let declared = self.provider.info().options.iter();
        declared.filter(|s| !(s.choices)(&self.model).is_empty())
    }

    /// The same profile with one option set, or cleared without a value.
    /// Refuses a value that is not confirmed for this exact model.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Profile editing accepts only options confirmed for this model"
        )
    )]
    pub fn with(&self, setting: &Setting, value: Option<&str>) -> Option<Self> {
        if value.is_some_and(|value| !(setting.choices)(&self.model).contains(&value)) {
            return None;
        }

        let mut next = self.clone();
        (setting.set)(&mut next.options, value);
        // An unknown word would clear the option instead of setting it.
        ((setting.get)(&next.options) == value).then_some(next)
    }

    /// The first option, with its value, that alone keeps this profile from
    /// being valid. None if clearing the options would not help.
    pub fn conflict(&self) -> Option<(&'static Setting, &'static str)> {
        let bare = Self {
            options: Options::default(),
            ..self.clone()
        };

        if !bare.valid() {
            return None;
        }

        self.unconfirmed()
    }

    fn unconfirmed(&self) -> Option<(&'static Setting, &'static str)> {
        let declared = self.provider.info().options.iter();
        declared
            .filter_map(|s| Some((s, (s.get)(&self.options)?)))
            .find(|(s, value)| !(s.choices)(&self.model).contains(value))
    }

    pub fn describe(&self) -> String {
        self.provider.describe(&self.model, &self.options)
    }
}
