//! The portable half of an agent and the operator-only half of its CLI.
//! Binding them is the only way a named profile can yield a launch.

use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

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
    /// Give the CLI an absolute command so losing the first PATH entry
    /// cannot run another installation. Bind changes to the file itself
    /// to the preview as well. Neither check executes the program.
    pub fn resolve(&self, path: &OsStr) -> Option<(Self, String)> {
        let runnable = |file: &Path| {
            file.is_file() && accessat(CWD, file, Access::EXEC_OK, AtFlags::EACCESS).is_ok()
        };

        let file = Path::new(&self.executable);

        let program = if file.is_absolute() {
            runnable(file).then(|| file.to_owned())?
        } else {
            process::search_dirs(path)
                .ok()?
                .into_iter()
                .map(|dir| dir.join(file))
                .find(|candidate| runnable(candidate))?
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
