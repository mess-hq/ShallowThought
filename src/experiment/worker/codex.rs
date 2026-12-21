//! One Codex exec turn. The CLI owns authentication and inference. Only
//! an allowlisted summary and the validated deliverable cross the handoff.

mod events;

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::{
    Assignment, Capture, Dispatch, Disposition, Error, Event, Response, Status, digest, failure,
};
use crate::experiment::plan::Plan;
use crate::experiment::process::BUDGET;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Operator {
    executable: String,
    cli_version: String,
    model: String,
    sandbox: String,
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
}

fn identifier(s: &str) -> bool {
    s.len() <= 96
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

impl Operator {
    pub fn valid(&self) -> bool {
        let path = Path::new(&self.executable);
        (identifier(&self.executable)
            || (path.is_absolute()
                && path.file_name().is_some()
                && !self.executable.contains('\0')))
            && self.settings().valid()
    }

    pub fn settings(&self) -> Settings {
        Settings {
            executable_sha256: digest(self.executable.as_bytes()),
            cli_version: self.cli_version.clone(),
            model: self.model.clone(),
            sandbox: self.sandbox.clone(),
        }
    }
}

impl Settings {
    pub fn valid(&self) -> bool {
        self.sandbox == "read-only"
            && identifier(&self.model)
            && self.cli_version.len() <= 32
            && self.cli_version.split('.').count() == 3
            && self
                .cli_version
                .split('.')
                .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
            && self.executable_sha256.len() == 64
            && self
                .executable_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Launch {
    config: Operator,
    max_elapsed_seconds: Option<u64>,
    home: PathBuf,
}

impl Launch {
    pub(in crate::experiment) fn new(
        config: Operator,
        max_elapsed_seconds: Option<u64>,
    ) -> Result<Self, Error> {
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")))
            .filter(|dir| dir.is_absolute())
            .ok_or_else(|| {
                Error::Invalid("set an absolute CODEX_HOME or HOME for the approved login".into())
            })?;
        Ok(Self {
            config,
            max_elapsed_seconds,
            home,
        })
    }
}

pub(in crate::experiment) fn authorize(
    plan: Option<&Plan>,
    launch: Option<&Launch>,
) -> Result<(), Error> {
    let selected = plan.and_then(|p| {
        let settings = p.effective.assignment.as_ref()?.codex.as_ref()?;
        Some((settings, p.effective.max_elapsed_seconds))
    });
    match (selected, launch) {
        (None, None) => Ok(()),
        (Some((settings, ceiling)), Some(launch))
            if launch.home.is_absolute()
                && launch.config.valid()
                && *settings == launch.config.settings()
                && ceiling == launch.max_elapsed_seconds.unwrap_or(BUDGET.as_secs()) =>
        {
            Ok(())
        }
        (Some(_), None) => Err(Error::Invalid(
            "Codex generation requires explicit --allow-codex and an approved ChatGPT login".into(),
        )),
        _ => Err(Error::Invalid(
            "--allow-codex requires the matching Codex assignment and environment".into(),
        )),
    }
}

const SCHEMA: &str = r#"{"type":"object","properties":{"claim":{"type":"string"},"source":{"type":"string"}},"required":["claim","source"],"additionalProperties":false}"#;

pub(super) fn command(
    launch: &Launch,
    task: &Assignment,
    baseline: &[u8],
    dir: &Path,
    path: &OsStr,
) -> io::Result<(Command, File)> {
    fs::write(dir.join("response.schema.json"), SCHEMA)?;
    // A private seekable file avoids both argv disclosure and blocking the
    // supervising thread on a child that stops reading its input.
    let mut prompt = tempfile::tempfile_in(dir)?;
    writeln!(
        prompt,
        "Propose one Go implementation for this deduplication assignment. Return only a JSON object with a short claim and the entire source for candidate.go. Do not use tools or write files. Begin the file with package main on its own line. Define func dedup(input []int) []int using the standard library only. Keep first-occurrence order, leave the input unchanged, preserve nil and non-nil empty slices. Do not include main or tests. State a claim, not test results.\nQuestion: {}\nPinned baseline:",
        task.question
    )?;
    prompt.write_all(baseline)?;
    prompt.rewind()?;

    let mut cmd = Command::new(&launch.config.executable);
    cmd.current_dir(dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("CODEX_HOME", &launch.home)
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
        &launch.config.model,
        "--json",
        "--output-schema",
        "response.schema.json",
        "-",
    ]);
    Ok((cmd, prompt))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    deny_unknown_fields,
    expecting = "a token usage object in worker evidence"
)]
pub(in crate::experiment) struct Usage {
    pub input_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_input_tokens: Option<u64>,
    pub output_tokens: u64,
    pub reasoning_output_tokens: Option<u64>,
}

impl Usage {
    fn empty(self) -> bool {
        self.input_tokens == 0
            && self.output_tokens == 0
            && self.cached_input_tokens.unwrap_or(0) == 0
            && self.cache_write_input_tokens.unwrap_or(0) == 0
            && self.reasoning_output_tokens.unwrap_or(0) == 0
    }

    pub fn valid(self) -> bool {
        (self.input_tokens != 0 || self.output_tokens != 0)
            && self
                .cached_input_tokens
                .is_none_or(|n| n <= self.input_tokens)
            && self
                .reasoning_output_tokens
                .is_none_or(|n| n <= self.output_tokens)
    }

    pub fn describe(usage: Option<Self>) -> String {
        let Some(u) = usage else {
            return "unknown".into();
        };
        let count = |n: Option<u64>| n.map_or_else(|| "unknown".to_owned(), |n| n.to_string());
        format!(
            "{} input ({} cached, {} written to cache), {} output ({} reasoning) tokens",
            u.input_tokens,
            count(u.cached_input_tokens),
            count(u.cache_write_input_tokens),
            u.output_tokens,
            count(u.reasoning_output_tokens)
        )
    }
}

#[derive(Default)]
pub(in crate::experiment) struct Observation {
    pub usage: Option<Usage>,
    pub observed_model: Option<String>,
}

// Replace the entire transcript, even on errors. A malformed response or a
// failed process must never be mistaken for a scripted terminal event.
pub(super) fn normalize(
    dispatch: &Dispatch,
    dir: &Path,
    capture: &mut Capture,
    observation: &mut Observation,
) -> Result<(), Disposition> {
    let stdout = std::mem::take(&mut capture.stdout);
    let stderr = std::mem::take(&mut capture.stderr);
    let proposal = events::parse(&stdout, observation);
    if capture.status != Status::Exit(0) {
        if matches!(capture.status, Status::Exit(_)) {
            if let Err(
                reason @ (Disposition::Quota | Disposition::Unauthenticated | Disposition::Refused),
            ) = proposal
            {
                return Err(reason);
            }
            if let Some(reason) = events::classify(&String::from_utf8_lossy(&stderr)) {
                return Err(reason);
            }
        }
        return Err(failure(&format!("Codex {}", capture.status)));
    }
    let proposal = proposal?;
    if let Some(model) = &observation.observed_model
        && !dispatch
            .assignment
            .codex
            .as_ref()
            .is_some_and(|s| &s.model == model)
    {
        return Err(failure("Codex reported a different model"));
    }
    let source = proposal.source.as_bytes();
    let event = Event {
        assignment_id: dispatch.assignment_id.clone(),
        attempt_id: dispatch.attempt_id.clone(),
        result: Response::Completed {
            claim: proposal.claim,
            candidate_sha256: digest(source),
        },
    };
    let bytes = serde_json::to_vec(&event).map_err(|_| failure("invalid Codex proposal"))?;
    if bytes.len() > dispatch.assignment.max_event_bytes {
        return Err(failure("Codex claim exceeds the worker event limit"));
    }
    File::create_new(dir.join(&dispatch.assignment.output))
        .and_then(|mut file| file.write_all(source))
        .map_err(|_| failure("cannot materialize Codex candidate"))?;
    capture.stdout = bytes;
    Ok(())
}
