//! One Codex exec turn. The CLI owns authentication and inference.

mod effort;
mod events;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::provider::{
    Adapter, Info, Installation, Login, Options, Policy, Profile, Task, executable, identifier,
    selector_digest,
};
use super::{Error, Observation, Proposal, Runtime, digest, live::ProtocolError};

pub(in crate::experiment) use effort::Effort;

pub(super) const INFO: Info = Info {
    name: "codex",
    label: "Codex",
    grant: "--allow-provider codex (or --allow-codex)",
    login: "approved ChatGPT login",
    controls: "read-only",
    version_help: "Enter the number alone, such as 0.179.0.",
    model_help: "Enter one exact model ID that your account offers. In codex, /model lists them.",
    sandbox: Some(SANDBOX),
    options: &[effort::SETTING],
    installation: |cli| version(&cli.cli_version),
    profile: supported,
};
/// Codex reads its login itself, so starting it sends the prompt. Saved
/// Codex settings carry no policy version, so a different policy here would
/// make replay refuse the planning records that this one produced.
pub(super) const LAUNCH: Policy = Policy::Direct;
const REQUIREMENTS: &str = "select a Codex profile with [providers.codex] executable, cli_version and sandbox = \"read-only\"";
const SANDBOX: &str = "read-only";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Operator {
    executable: String,
    cli_version: String,
    model: String,
    sandbox: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<Effort>,
}

impl Operator {
    pub(super) fn new(cli: &Installation, profile: &Profile) -> Self {
        Self {
            executable: cli.executable.clone(),
            cli_version: cli.cli_version.clone(),
            model: profile.model.clone(),
            sandbox: SANDBOX.into(),
            reasoning_effort: profile.options.reasoning_effort,
        }
    }

    fn valid(&self) -> bool {
        executable(&self.executable) && self.settings().valid()
    }

    fn settings(&self) -> Settings {
        Settings {
            executable_sha256: digest(self.executable.as_bytes()),
            cli_version: self.cli_version.clone(),
            model: self.model.clone(),
            sandbox: self.sandbox.clone(),
            reasoning_effort: self.reasoning_effort,
        }
    }
}

impl Adapter for Operator {
    fn runtime(&self) -> Result<Runtime, &'static str> {
        if !self.valid() {
            return Err(REQUIREMENTS);
        }

        Ok(Runtime::Codex {
            codex: self.settings(),
        })
    }

    fn login(&self) -> Result<Login, Error> {
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
            .filter(|dir| dir.is_absolute())
            .ok_or_else(|| {
                Error::Invalid("set an absolute CODEX_HOME or HOME for the approved login".into())
            })?;
        Ok(Login { home, config: None })
    }

    fn private_dirs(&self, login: &Login) -> Vec<PathBuf> {
        vec![login.home.clone()]
    }

    fn program(&self) -> &str {
        &self.executable
    }

    fn environment(&self, login: &Login) -> io::Result<Vec<(String, OsString)>> {
        Ok(vec![("CODEX_HOME".into(), login.home.clone().into())])
    }

    fn workspace(&self) -> &'static [&'static str] {
        &["HOME", "TMPDIR"]
    }

    fn turn(&self, cmd: &mut Command, dir: &Path, task: Task<'_>) -> io::Result<()> {
        fs::write(dir.join("response.schema.json"), task.schema())?;
        cmd.args([
            "exec",
            "--sandbox",
            SANDBOX,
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

        if let Some(effort) = self.reasoning_effort {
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
            &self.model,
            "--json",
            "--output-schema",
            "response.schema.json",
            "-",
        ]);
        Ok(())
    }

    fn proposal(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        classify(events::parse(stdout, obs), stderr, success)
    }

    fn message(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<String, ProtocolError> {
        classify(events::message(stdout, obs), stderr, success)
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
        self.sandbox == SANDBOX
            && identifier(&self.model)
            && version(&self.cli_version)
            && selector_digest(&self.executable_sha256)
    }
}

/// Naming every option keeps one meant for another CLI from passing here.
fn supported(profile: &Profile) -> bool {
    let Options {
        reasoning_effort: _,
        effort: None,
    } = profile.options
    else {
        return false;
    };
    identifier(&profile.model)
}

fn version(s: &str) -> bool {
    s.len() <= 32
        && s.split('.').count() == 3
        && s.split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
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
