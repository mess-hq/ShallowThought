//! Third protocol for tests only. The fixed executable emits the proposal
//! directly, with no session, reported model, usage or account.
use super::*;
use crate::experiment::evaluate::Object;

pub(super) const INFO: Info = Info {
    name: "echo",
    login_check: None,
    label: "Echo",
    grant: "--allow-provider echo",
    login: "approved fixture",
    controls: "local fixture",
    version_help: "Enter 1.0.0.",
    model_help: "Enter fixture.",
};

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

pub(super) fn login() -> Login {
    Login {
        home: "/".into(),
        config: None,
    }
}

pub(super) fn command(dir: &Path, path: &OsStr) -> Command {
    let mut cmd = Command::new("fixture-echo");
    cmd.current_dir(dir).env_clear().env("PATH", path);
    cmd
}

pub(super) fn decode(stdout: &[u8]) -> Result<Proposal, ProtocolError> {
    serde_json::from_slice(stdout)
        .map(|Object(proposal)| proposal)
        .map_err(|_| ProtocolError::Invalid("invalid Echo proposal"))
}

pub(super) fn message(stdout: &[u8]) -> Result<String, ProtocolError> {
    std::str::from_utf8(stdout)
        .map(str::to_owned)
        .map_err(|_| ProtocolError::Invalid("invalid Echo message"))
}
