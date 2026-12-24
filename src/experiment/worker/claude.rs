//! One local Claude Code print session. Authentication belongs to the CLI.

mod auth;
mod effort;
mod result;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::provider::{
    Adapter, Check, Info, Installation, Login, Options, Policy, Profile, Task, executable,
    selector_digest,
};
use super::{Error, Observation, Proposal, Runtime, digest, live::ProtocolError};

pub(in crate::experiment) use effort::Effort;

pub(super) const INFO: Info = Info {
    name: "claude",
    label: "Claude Code",
    grant: "--allow-provider claude",
    login: "approved Claude subscription login with no extra charges",
    // This description is included verbatim in historical v5 reports.
    controls: "restricted, safe mode, no built-in tools or configured MCP, MCP tools denied, managed policy may still apply",
    version_help: "Enter the number alone. Use 2.1.353 or a later 2.1 release.",
    model_help: "Enter a full model ID with its version, such as claude-fable-5. An alias such as opus is refused.",
    sandbox: None,
    options: &[effort::SETTING],
    installation: |cli| version(&cli.cli_version),
    profile: supported,
};
const CHECK: Check = Check {
    disclosure: "Before each Claude Code call, a private subscription check runs without the prompt. No API key or fallback model is allowed.",
    condition: "a private subscription check before generation",
    arguments: &[
        "--restricted",
        "--safe-mode",
        "--strict-mcp-config",
        "--settings",
        CLI_SETTINGS,
        "auth",
        "status",
        "--json",
    ],
    confirmed: auth::subscription,
    confirmation: "Claude Code subscription authentication confirmed. No generation authorized",
    refusal: "Claude Code subscription authentication unconfirmed. Generation was not started",
};
const REQUIREMENTS: &str = "select a Claude profile with [providers.claude] executable, cli_version and a full versioned model ID";
const POLICY: &str = "restricted-print-v2";
const CLI_SETTINGS: &str =
    r#"{"disableAllHooks":true,"forceLoginMethod":"claudeai","fallbackModel":[]}"#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Operator {
    executable: String,
    cli_version: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<Effort>,
}

impl Operator {
    pub(super) fn new(cli: &Installation, profile: &Profile) -> Self {
        Self {
            executable: cli.executable.clone(),
            cli_version: cli.cli_version.clone(),
            model: profile.model.clone(),
            effort: profile.options.effort,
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
            policy: POLICY.into(),
            effort: self.effort,
        }
    }
}

impl Adapter for Operator {
    fn runtime(&self) -> Result<Runtime, &'static str> {
        if !self.valid() {
            return Err(REQUIREMENTS);
        }

        Ok(Runtime::Claude {
            provider: self.settings(),
        })
    }

    fn login(&self) -> Result<Login, Error> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        // Setting CLAUDE_CONFIG_DIR when the client did not supply it can
        // select a different keychain entry, even for the default directory.
        let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        let login = Login { home, config };

        if !login.valid() {
            return Err(Error::Invalid(
                "Claude login needs an absolute HOME and, if set, absolute CLAUDE_CONFIG_DIR"
                    .into(),
            ));
        }

        Ok(login)
    }

    /// Claude needs HOME for login. Excluding the whole directory would
    /// hide ordinary project checkouts as well as its private settings.
    fn private_dirs(&self, login: &Login) -> Vec<PathBuf> {
        let mut dirs = vec![login.home.join(".claude")];
        dirs.extend(login.config.iter().cloned());
        dirs
    }

    fn program(&self) -> &str {
        &self.executable
    }

    fn environment(&self, login: &Login) -> io::Result<Vec<(String, OsString)>> {
        // Bare mode skips the subscription login. Safe mode preserves it, but
        // neither these flags nor a clean environment override managed policy.
        let mut variables: Vec<(String, OsString)> = vec![
            ("HOME".into(), login.home.clone().into()),
            ("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS".into(), "1".into()),
            ("CLAUDE_CODE_MAX_RETRIES".into(), "0".into()),
            // This limit counts the first attempt, unlike transport retries.
            ("MAX_STRUCTURED_OUTPUT_RETRIES".into(), "1".into()),
        ];

        if let Some(dir) = &login.config {
            variables.push(("CLAUDE_CONFIG_DIR".into(), dir.into()));
        }

        // Neither the operator nor a warm daemon's environment is
        // authoritative for the Keychain account.
        #[cfg(target_os = "macos")]
        variables.push(("USER".into(), auth::account_name()?));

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
            variables.push((format!("CLAUDE_CODE_DISABLE_{feature}"), "1".into()));
        }

        Ok(variables)
    }

    // HOME stays with the approved account, unlike a Codex HOME.
    fn workspace(&self) -> &'static [&'static str] {
        &["TMPDIR"]
    }

    fn turn(&self, cmd: &mut Command, _: &Path, task: Task<'_>) -> io::Result<()> {
        let prompt = match task {
            Task::Candidate => {
                "Return the requested structured proposal using only the supplied assignment. Do not access files or run commands."
            }
            Task::Reply(_) => {
                "Follow the role and instructions in the supplied JSON only. Return the requested structured response. Never use tools, access files, fetch or execute."
            }
        };

        cmd.args([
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
            &self.model,
        ]);

        if let Some(effort) = self.effort {
            cmd.args(["--effort", effort.name()]);
        }

        cmd.args(["--output-format", "json", "--json-schema", task.schema()]);
        Ok(())
    }

    // Claude Code can report helper models beside the requested one.
    fn proposal(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<Proposal, ProtocolError> {
        result::decode(&self.model, stdout, stderr, success, obs)
    }

    fn message(
        &self,
        stdout: &[u8],
        stderr: &[u8],
        success: bool,
        obs: &mut Observation,
    ) -> Result<String, ProtocolError> {
        result::read_only_message(&self.model, stdout, stderr, success, obs)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Settings {
    executable_sha256: String,
    pub cli_version: String,
    pub model: String,
    policy: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "effort::present"
    )]
    pub(super) effort: Option<Effort>,
}

impl Settings {
    /// Only the current policy can launch, and it needs a fresh check.
    /// Earlier evidence stays readable and grants nothing.
    pub(super) fn launch(&self) -> Option<Policy> {
        (self.policy == POLICY).then_some(Policy::Checked(&CHECK))
    }

    pub fn valid(&self) -> bool {
        version(&self.cli_version) && model_id(&self.model)
            && selector_digest(&self.executable_sha256)
            // Old v5 evidence remains readable. Operator::settings only
            // emits the checked policy, so an old selection cannot launch.
            && matches!(self.policy.as_str(), "restricted-print-v1" | POLICY)
            // No launch under the earlier policy could request an effort.
            && (self.effort.is_none() || self.policy == POLICY)
            && confirmed(&self.model, self.effort)
    }
}

/// Naming every option keeps one meant for another CLI from passing here.
fn supported(profile: &Profile) -> bool {
    let Options {
        reasoning_effort: None,
        effort,
    } = profile.options
    else {
        return false;
    };
    model_id(&profile.model) && confirmed(&profile.model, effort)
}

fn confirmed(model: &str, effort: Option<Effort>) -> bool {
    effort.is_none_or(|level| effort::levels(model).contains(&level))
}

// 2.1.353 makes earlier background answers visible in JSON.
fn version(s: &str) -> bool {
    s.strip_prefix("2.1.").is_some_and(|patch| {
        !patch.starts_with('0')
            && patch.bytes().all(|b| b.is_ascii_digit())
            && patch.parse::<u32>().is_ok_and(|n| n >= 353)
    })
}

/// The CLI cannot report a total without all three disjoint inputs.
/// It reports no separate reasoning count. The common usage check also
/// verifies the sum and rejects overflow and contradictory partial totals.
pub(super) fn reply_observation(observation: &Observation) -> bool {
    observation.observed_model.as_deref().is_none_or(model_id)
        && observation.usage.is_none_or(|usage| {
            usage.reasoning_output_tokens.is_none()
                && (usage.input_tokens.is_none() || usage.uncached_input_tokens.is_some())
        })
}

// Short aliases can change resolution between preview and launch. Keep
// the operator's explicit version, including any date suffix, verbatim.
fn model_id(model: &str) -> bool {
    let mut parts = model.split('-');
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    model.len() <= 96
        && parts.next() == Some("claude")
        && matches!(parts.next(), Some("sonnet" | "opus" | "haiku" | "fable"))
        && parts.next().is_some_and(numeric)
        && parts.all(numeric)
}
