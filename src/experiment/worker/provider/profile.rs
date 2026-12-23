//! The portable half of an agent and the operator-only half of its CLI.
//! Binding them is the only way a named profile can yield a launch.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Access, AtFlags, CWD, accessat};
use serde::{Deserialize, Serialize};

use super::{Operator, Provider, claude, codex, executable, identifier};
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
            sandbox: (provider == Provider::Codex).then(|| "read-only".into()),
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
        executable(&self.executable)
            && match provider {
                Provider::Codex => {
                    self.sandbox.as_deref() == Some("read-only")
                        && codex::version(&self.cli_version)
                }
                Provider::Claude => self.sandbox.is_none() && claude::version(&self.cli_version),
                #[cfg(test)]
                Provider::Echo => {
                    self.sandbox.is_none()
                        && Path::new(&self.executable).ends_with("fixture-echo")
                        && self.cli_version == "1.0.0"
                }
            }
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
    pub fn valid(&self) -> bool {
        match self.provider {
            Provider::Codex => identifier(&self.model),
            Provider::Claude => claude::model_id(&self.model) && self.options.empty(),
            #[cfg(test)]
            Provider::Echo => self.model == "fixture" && self.options.empty(),
        }
    }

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

    pub fn describe(&self) -> String {
        self.provider
            .describe(&self.model, self.options.reasoning_effort)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Options {
    pub reasoning_effort: Option<Effort>,
}

impl Options {
    fn empty(&self) -> bool {
        self.reasoning_effort.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::experiment) enum Effort {
    Low,
    Medium,
    High,
}

impl Effort {
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}
