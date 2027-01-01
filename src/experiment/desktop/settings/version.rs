//! The only executable action in Settings. The process supervisor closes
//! stdin, bounds both streams and reaps the group, also on cancellation.

use std::ffi::OsStr;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::{Error, Provider, valid_path};
use crate::experiment::{
    process::{self, Local, Status},
    worker::Installation,
};

/// Keep a successful read tied to the same file when other edits cause
/// Settings to check the form again. Manual declarations need no probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRead {
    pub(super) program: (String, String),
    pub number: String,
}

impl Provider {
    pub fn read_version(self, file: &str, cancel: &AtomicBool) -> Result<VersionRead, Error> {
        if !valid_path(file) {
            return Err(Error::Invalid(
                "Choose an absolute executable path first.".into(),
            ));
        }

        let installation = Installation::declared(self.adapter(), file, "");
        let identity = || installation.resolve(OsStr::new("")).map(|(_, id)| id);
        let before = identity().ok_or_else(failed)?;
        let path = process::search_path();
        process::search_dirs(&path)?;
        let mut local = Local::new(cancel, Instant::now() + Duration::from_secs(3))?;
        let mut command = Command::new(file);
        command
            .arg("--version")
            .env_clear()
            .env("PATH", path)
            .env("HOME", local.home())
            .current_dir(local.home());
        let scratch = tempfile::tempdir_in(local.home())?;
        let running = local
            .launch_private(&mut command, scratch, Stdio::null())
            .map_err(|_| failed())?;
        let capture = local.finish(running).map_err(|_| failed())?;

        match capture.status {
            Status::Exit(0) if identity().as_ref() == Some(&before) => Ok(VersionRead {
                program: (file.to_owned(), before),
                number: parse(self, &capture.stdout).ok_or_else(failed)?,
            }),
            Status::Timeout => Err(Error::Invalid(
                "Version check timed out. Enter it manually.".into(),
            )),
            _ => Err(failed()),
        }
    }
}

// Never reflect arbitrary process output into the UI or the settings file.
fn parse(provider: Provider, bytes: &[u8]) -> Option<String> {
    let value = std::str::from_utf8(bytes).ok()?.trim();

    let version = match provider {
        Provider::Codex => value.strip_prefix("codex-cli ").unwrap_or(value),
        Provider::Claude => value.strip_suffix(" (Claude Code)").unwrap_or(value),
    };

    let kind = provider.adapter();
    Installation::declared(kind, kind.info().name, version)
        .valid(kind)
        .then(|| version.into())
}

fn failed() -> Error {
    Error::Invalid("Could not read a supported version. Enter it manually.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_only_one_recognized_version_of_the_selected_cli() {
        let codex = |v| parse(Provider::Codex, v);
        let claude = |v| parse(Provider::Claude, v);

        assert_eq!(codex(b"codex-cli 0.179.0\n").as_deref(), Some("0.179.0"));
        assert_eq!(
            claude(b"2.1.353 (Claude Code)\n").as_deref(),
            Some("2.1.353")
        );
        assert_eq!(claude(b"2.1.352"), None);
        assert_eq!(codex(b"2.1.353 (Claude Code)\n"), None);
        assert_eq!(codex(b"codex-cli 0.179.0\nextra\n"), None);
        assert_eq!(codex(b"\xff"), None);
    }
}
