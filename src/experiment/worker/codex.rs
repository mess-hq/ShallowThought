//! One Codex exec turn. The CLI owns authentication and inference.

mod events;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::provider::{
    Effort, Info, Installation, Login, Profile, executable, identifier, selector_digest,
};
use super::{Error, Observation, Proposal, digest, live::ProtocolError};

pub(super) const INFO: Info = Info {
    name: "codex",
    login_check: None,
    label: "Codex",
    grant: "--allow-provider codex (or --allow-codex)",
    login: "approved ChatGPT login",
    controls: "read-only",
    version_help: "Enter the number alone, such as 0.179.0.",
    model_help: "Enter one exact model ID that your account offers. In codex, /model lists them.",
};
pub(super) const REQUIREMENTS: &str = "select a Codex profile with [providers.codex] executable, cli_version and sandbox = \"read-only\"";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Operator {
    executable: String,
    cli_version: String,
    model: String,
    sandbox: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reasoning_effort: Option<Effort>,
}

impl Operator {
    pub(super) fn new(cli: &Installation, profile: &Profile) -> Self {
        Self {
            executable: cli.executable.clone(),
            cli_version: cli.cli_version.clone(),
            model: profile.model.clone(),
            sandbox: "read-only".into(),
            reasoning_effort: profile.options.reasoning_effort,
        }
    }

    pub fn valid(&self) -> bool {
        executable(&self.executable) && self.settings().valid()
    }

    pub fn settings(&self) -> Settings {
        Settings {
            executable_sha256: digest(self.executable.as_bytes()),
            cli_version: self.cli_version.clone(),
            model: self.model.clone(),
            sandbox: self.sandbox.clone(),
            reasoning_effort: self.reasoning_effort,
        }
    }
}

// Bind the operator's selection to the assignment without publishing paths.
// The CLI reports no version in JSONL. The operator checks it before opt-in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Settings {
    executable_sha256: String,
    pub cli_version: String,
    pub model: String,
    sandbox: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reasoning_effort: Option<Effort>,
}

impl Settings {
    pub fn valid(&self) -> bool {
        self.sandbox == "read-only"
            && identifier(&self.model)
            && version(&self.cli_version)
            && selector_digest(&self.executable_sha256)
    }
}

pub(super) fn version(s: &str) -> bool {
    s.len() <= 32
        && s.split('.').count() == 3
        && s.split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

pub(super) fn login() -> Result<Login, Error> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| {
            Error::Invalid("set an absolute CODEX_HOME or HOME for the approved login".into())
        })?;
    Ok(Login { home, config: None })
}

pub(super) fn command(
    config: &Operator,
    login: &Login,
    dir: &Path,
    path: &OsStr,
    schema: &str,
) -> io::Result<Command> {
    fs::write(dir.join("response.schema.json"), schema)?;
    let mut cmd = Command::new(&config.executable);
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("CODEX_HOME", &login.home)
        .args([
            "exec",
            "--sandbox",
            "read-only",
            "--ephemeral",
            "--skip-git-repo-check",
            "--ignore-user-config",
            "--ignore-rules",
            "--no-subagents",
        ]);

    for feature in [
        "multi_agent_v2",
        "shell_tool",
        "unified_exec",
        "shell_snapshot",
        "view_image",
        "image_generation",
        "browser_use_external",
        "hooks",
        "plugins",
        "apps",
        "memories",
        "unbounded_connection_retries",
    ] {
        cmd.args(["--disable", feature]);
    }

    if let Some(effort) = config.reasoning_effort {
        cmd.args([
            "-c",
            &format!("model_reasoning_effort=\"{}\"", effort.name()),
        ]);
    }

    cmd.args([
        "-c",
        "approval_policy=\"never\"",
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "forced_login_method=\"chatgpt\"",
        "-c",
        "project_doc_max_bytes=0",
        "--model",
        &config.model,
        "--json",
        "--output-schema",
        "response.schema.json",
        "-",
    ]);
    Ok(cmd)
}

pub(super) fn decode(
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    observation: &mut Observation,
) -> Result<Proposal, ProtocolError> {
    classify(events::parse(stdout, observation), stderr, success)
}

pub(super) fn research_message(
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    observation: &mut Observation,
) -> Result<String, ProtocolError> {
    classify(events::message(stdout, observation), stderr, success)
}

fn classify<T>(
    result: Result<T, ProtocolError>,
    stderr: &[u8],
    success: bool,
) -> Result<T, ProtocolError> {
    if !success
        && !matches!(
            result,
            Err(ProtocolError::Quota | ProtocolError::Unauthenticated | ProtocolError::Refused)
        )
        && let Some(reason) = events::classify(&String::from_utf8_lossy(stderr))
    {
        return Err(reason);
    }

    result
}
