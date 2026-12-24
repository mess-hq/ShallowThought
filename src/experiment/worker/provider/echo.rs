//! Third protocol for tests only. The fixed executable emits the proposal
//! directly, with no session, reported model, usage or account.
use std::ffi::OsString;
use std::process::Command;

use super::*;
use crate::experiment::evaluate::Object;

pub(super) const INFO: Info = Info {
    name: "echo",
    label: "Echo",
    grant: "--allow-provider echo",
    login: "approved fixture",
    controls: "local fixture",
    version_help: "Enter 1.0.0.",
    model_help: "Enter fixture.",
    sandbox: None,
    options: &[],
    installation: |cli| {
        Path::new(&cli.executable).ends_with("fixture-echo") && cli.cli_version == "1.0.0"
    },
    profile: |profile| profile.model == "fixture" && profile.options.empty(),
};
pub(super) const LAUNCH: Policy = Policy::Direct;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Settings {
    pub model: String,
}

impl Settings {
    pub fn valid(&self) -> bool {
        self.model == "fixture"
    }
}

impl Adapter for Settings {
    fn runtime(&self) -> Result<Runtime, &'static str> {
        if !self.valid() {
            return Err("expected fixture model");
        }

        Ok(Runtime::Echo {
            provider: self.clone(),
        })
    }

    fn login(&self) -> Result<Login, Error> {
        Ok(Login {
            home: "/".into(),
            config: None,
        })
    }

    fn private_dirs(&self, _: &Login) -> Vec<PathBuf> {
        vec![]
    }

    fn program(&self) -> &str {
        "fixture-echo"
    }

    fn environment(&self, _: &Login) -> io::Result<Vec<(String, OsString)>> {
        Ok(vec![])
    }

    fn workspace(&self) -> &'static [&'static str] {
        &[]
    }

    fn turn(&self, _: &mut Command, _: &Path, _: Task<'_>) -> io::Result<()> {
        Ok(())
    }

    fn proposal(
        &self,
        stdout: &[u8],
        _: &[u8],
        _: bool,
        _: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        serde_json::from_slice(stdout)
            .map(|Object(proposal)| proposal)
            .map_err(|_| ProtocolError::Invalid("invalid Echo proposal"))
    }

    fn message(
        &self,
        stdout: &[u8],
        _: &[u8],
        _: bool,
        _: &mut Observation,
    ) -> Result<String, ProtocolError> {
        std::str::from_utf8(stdout)
            .map(str::to_owned)
            .map_err(|_| ProtocolError::Invalid("invalid Echo message"))
    }
}
