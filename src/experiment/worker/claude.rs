//! One local Claude Code print session. Authentication belongs to the CLI.

mod auth;
mod result;

pub(super) use result::read_only_message;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::provider::{
    Info, Installation, Invocation, Login, Preflight, Profile, executable, selector_digest,
};
use super::{Error, Observation, Proposal, digest, live::ProtocolError, live::SCHEMA};

pub(super) const INFO: Info = Info {
    name: "claude",
    login_check: Some(
        "Before each Claude Code call, a private subscription check runs without the prompt. No API key or fallback model is allowed.",
    ),
    label: "Claude Code",
    grant: "--allow-provider claude",
    login: "approved Claude subscription login with no extra charges and a private subscription check before generation",
    // This description is included verbatim in historical v5 reports.
    controls: "restricted, safe mode, no built-in tools or configured MCP, MCP tools denied, managed policy may still apply",
    version_help: "Enter the number alone. Use 2.1.353 or a later 2.1 release.",
    model_help: "Enter a full model ID with its version, such as claude-fable-5. An alias such as opus is refused.",
};
pub(super) const REQUIREMENTS: &str = "select a Claude profile with [providers.claude] executable, cli_version and a full versioned model ID";
const POLICY: &str = "restricted-print-v2";
const CLI_SETTINGS: &str =
    r#"{"disableAllHooks":true,"forceLoginMethod":"claudeai","fallbackModel":[]}"#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Operator {
    executable: String,
    cli_version: String,
    model: String,
}

impl Operator {
    pub(super) fn new(cli: &Installation, profile: &Profile) -> Self {
        Self {
            executable: cli.executable.clone(),
            cli_version: cli.cli_version.clone(),
            model: profile.model.clone(),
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
            policy: POLICY.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Settings {
    executable_sha256: String,
    pub cli_version: String,
    pub model: String,
    policy: String,
}

impl Settings {
    pub(super) fn checked(&self) -> bool {
        self.policy == POLICY
    }

    pub fn valid(&self) -> bool {
        version(&self.cli_version) && model_id(&self.model)
            && selector_digest(&self.executable_sha256)
            // Old v5 evidence remains readable. Operator::settings only
            // emits the checked policy, so an old selection cannot launch.
            && matches!(self.policy.as_str(), "restricted-print-v1" | POLICY)
    }
}

// 2.1.353 makes earlier background answers visible in JSON.
pub(super) fn version(s: &str) -> bool {
    s.strip_prefix("2.1.").is_some_and(|patch| {
        !patch.starts_with('0')
            && patch.bytes().all(|b| b.is_ascii_digit())
            && patch.parse::<u32>().is_ok_and(|n| n >= 353)
    })
}

// Short aliases can change resolution between preview and launch. Keep
// the operator's explicit version, including any date suffix, verbatim.
pub(super) fn model_id(model: &str) -> bool {
    let mut parts = model.split('-');
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    model.len() <= 96
        && parts.next() == Some("claude")
        && matches!(parts.next(), Some("sonnet" | "opus" | "haiku" | "fable"))
        && parts.next().is_some_and(numeric)
        && parts.all(numeric)
}

pub(super) fn login() -> Result<Login, Error> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    // Setting CLAUDE_CONFIG_DIR when the client did not supply it can
    // select a different keychain entry, even for the default directory.
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let login = Login { home, config };

    if !login.valid() {
        return Err(Error::Invalid(
            "Claude login needs an absolute HOME and, if set, absolute CLAUDE_CONFIG_DIR".into(),
        ));
    }

    Ok(login)
}

pub(super) fn prepare(
    config: &Operator,
    login: &Login,
    dir: &Path,
    path: &OsStr,
) -> io::Result<Invocation> {
    invocation(
        config,
        login,
        dir,
        path,
        SCHEMA,
        "Return the requested structured proposal using only the supplied assignment. Do not access files or run commands.",
    )
}

pub(super) fn read_only(
    config: &Operator,
    login: &Login,
    dir: &Path,
    path: &OsStr,
    schema: &str,
) -> io::Result<Invocation> {
    invocation(
        config,
        login,
        dir,
        path,
        schema,
        "Follow the role and instructions in the supplied JSON only. Return the requested structured response. Never use tools, access files, fetch or execute.",
    )
}

fn invocation(
    config: &Operator,
    login: &Login,
    dir: &Path,
    path: &OsStr,
    schema: &str,
    prompt: &str,
) -> io::Result<Invocation> {
    // Resolve once for both processes. Neither the operator nor a warm
    // daemon's environment is authoritative for the Keychain account.
    let mut status = environment(config, login, dir, path);
    let mut generate = environment(config, login, dir, path);

    #[cfg(target_os = "macos")]
    {
        let user = auth::account_name()?;
        status.env("USER", &user);
        generate.env("USER", user);
    }

    status.args([
        "--restricted",
        "--safe-mode",
        "--strict-mcp-config",
        "--settings",
        CLI_SETTINGS,
        "auth",
        "status",
        "--json",
    ]);

    generate.args([
        "-p",
        "--restricted",
        "--safe-mode",
        "--tools",
        "",
        "--strict-mcp-config",
        "--disallowedTools",
        "mcp__*",
        "--settings",
        CLI_SETTINGS,
        "--disable-slash-commands",
        "--no-chrome",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--no-session-persistence",
        "--system-prompt-snapshot",
        "off",
        "--prompt-suggestions",
        "false",
        "--max-turns",
        "1",
        "--system-prompt",
        prompt,
        "--model",
        &config.model,
        "--output-format",
        "json",
        "--json-schema",
        schema,
    ]);
    Ok(Invocation {
        generate,
        preflight: Some(Preflight {
            command: status,
            confirmed: auth::subscription,
            confirmation: "Claude Code subscription authentication confirmed. No generation authorized",
            refusal: "Claude Code subscription authentication unconfirmed. Generation was not started",
        }),
    })
}

// Claude Code can report helper models beside the requested one.
pub(super) fn decode(
    config: &Operator,
    stdout: &[u8],
    stderr: &[u8],
    success: bool,
    obs: &mut Observation,
) -> Result<Proposal, ProtocolError> {
    result::decode(&config.model, stdout, stderr, success, obs)
}

fn environment(config: &Operator, login: &Login, dir: &Path, path: &OsStr) -> Command {
    // Bare mode skips the subscription login. Safe mode preserves it, but
    // neither these flags nor a clean environment override managed policy.
    let mut cmd = Command::new(&config.executable);
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &login.home)
        .env("TMPDIR", dir)
        .env("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS", "1")
        .env("CLAUDE_CODE_MAX_RETRIES", "0")
        // This limit counts the first attempt, unlike transport retries.
        .env("MAX_STRUCTURED_OUTPUT_RETRIES", "1");

    if let Some(config_dir) = &login.config {
        cmd.env("CLAUDE_CONFIG_DIR", config_dir);
    }

    for feature in [
        "AGENT_VIEW",
        "BACKGROUND_TASKS",
        "BUNDLED_SKILLS",
        "CLAUDE_MDS",
        "FILE_MENTIONS",
        "GIT_INSTRUCTIONS",
        "LEGACY_MODEL_REMAP",
        "MODEL_ACCESS_FALLBACK",
        "NONESSENTIAL_TRAFFIC",
        "NONSTREAMING_FALLBACK",
        "REFUSAL_FALLBACK",
        "REPLAYED_THINKING_PROBE",
    ] {
        cmd.env(format!("CLAUDE_CODE_DISABLE_{feature}"), "1");
    }

    cmd
}
