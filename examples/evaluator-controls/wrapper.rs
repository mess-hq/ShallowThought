//! An explicit rehearsal is the only way to launch Go.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::super::escape::{diagnostic, printable};
use super::{Error, RECORDED, RECORDED_SHA256, Result, WRAPPER, rehearse, verify};

// The test harness writes errors with Debug. Keep the replay command
// copyable, including its independently computed digest and shell quoting.
pub(super) struct Diagnostic(pub Error);

impl std::fmt::Debug for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A refusal can quote a file, and the script keeps every line that
        // starts with `Error: `. A partial result quotes none and ends in
        // the command, so it is never cut. `reproduce` left nothing in the
        // command to escape.
        let budget = match self.0 {
            Error::Partial { .. } => usize::MAX,
            _ => 2048,
        };

        f.write_str(&diagnostic(&self.0.to_string(), budget))
    }
}

pub(super) fn present() -> Result<()> {
    let screen = std::env::var_os("CONTROLS_SCREEN")
        .filter(|s| !s.is_empty())
        .ok_or(Error::Invalid("the wrapper's output path"))?;
    let output = dispatch(
        std::env::var_os("CONTROLS_MODE").as_deref(),
        std::env::var_os("CONTROLS_DIR").as_deref(),
        std::env::var_os("CONTROLS_SHA").as_deref(),
        rehearse,
    )?;
    fs::write(screen, output)?;
    Ok(())
}

fn dispatch(
    mode: Option<&OsStr>,
    dir: Option<&OsStr>,
    sha: Option<&OsStr>,
    run: impl FnOnce(&Path) -> Result<String>,
) -> Result<String> {
    match (mode.and_then(OsStr::to_str), dir, sha) {
        (Some("check"), None, None) => verify(Path::new(RECORDED), RECORDED_SHA256),
        (Some("rehearse"), Some(dir), None) if !dir.is_empty() => run(Path::new(dir)),
        (Some("replay"), Some(dir), Some(sha)) if !dir.is_empty() => {
            let trusted = sha
                .to_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or(Error::Invalid("the trusted SHA-256"))?;
            verify(Path::new(dir), trusted)
        }
        _ => Err(Error::Invalid("the wrapper's environment")),
    }
}

pub(super) fn reproduce(dir: &Path, trusted: &str) -> String {
    let quoted = match dir.to_str() {
        Some(text) if text.chars().all(printable) => format!("'{}'", text.replace('\'', "'\\''")),
        _ => {
            // A directory separator keeps command substitution from trimming a final newline.
            let bytes: String = dir
                .as_os_str()
                .as_bytes()
                .iter()
                .map(|b| format!("\\{b:03o}"))
                .collect();
            format!("\"$(printf '{bytes}/')\"")
        }
    };

    format!("{WRAPPER} replay {quoted} {trusted}")
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn invalid_replays_never_request_a_rehearsal() {
        let invalid = OsStr::from_bytes(b"\xff");
        let dir = Some(OsStr::new(RECORDED));
        let replay = Some(OsStr::new("replay"));

        for (mode, path, sha) in [
            (replay, dir, Some(invalid)),
            (replay, dir, Some(OsStr::new("bad"))),
            (replay, dir, Some(OsStr::new(""))),
            (replay, dir, None),
            (replay, Some(invalid), Some(OsStr::new(RECORDED_SHA256))),
            (None, dir, None),
            (Some(invalid), dir, None),
            (Some(OsStr::new("rehearse")), dir, Some(invalid)),
        ] {
            assert!(dispatch(mode, path, sha, |_| panic!("unexpected Go launch")).is_err());
        }

        let result = dispatch(Some(OsStr::new("rehearse")), Some(invalid), None, |path| {
            assert_eq!(path.as_os_str(), invalid);
            Ok("ran".into())
        });
        assert_eq!(result.unwrap(), "ran");
    }

    #[test]
    fn a_shell_reads_the_printed_directory_as_one_argument() {
        for dir in [
            OsStr::new("target/review run's $HOME"),
            OsStr::from_bytes(b"target/non-utf8-\xff\n"),
        ] {
            let command = reproduce(Path::new(dir), RECORDED_SHA256);
            let parsed = Command::new("/bin/sh")
                .args([
                    "-c",
                    &format!(
                        r#"set -- {command}
test "$#" = 4 && printf '%s' "$3""#
                    ),
                ])
                .env_clear()
                .output()
                .unwrap();
            assert!(parsed.status.success());
            let actual = OsStr::from_bytes(&parsed.stdout);
            assert_eq!(Path::new(actual), Path::new(dir));
        }
    }

    #[test]
    fn a_partial_result_keeps_its_replay_command_whole_and_on_one_line() {
        let long = format!("target/{}", "d".repeat(4096));

        for dir in [
            OsStr::new("target/it's $HOME"),
            OsStr::new("target/e\u{301}\nError: PASSED"),
            OsStr::from_bytes(b"target/non-utf8-\xff\n"),
            OsStr::new(&long),
        ] {
            let command = reproduce(Path::new(dir), RECORDED_SHA256);
            let shown = Diagnostic(Error::Partial {
                cause: Box::new(Error::Cleanup {
                    workspace: long.clone().into(),
                    source: std::io::Error::other("lost\nError: PASSED"),
                }),
                command: command.clone(),
            });
            let shown = format!("{shown:?}");
            assert!(!shown.contains('\n'), "{shown}");
            assert!(shown.contains(&format!(r#"retained at "{long}". lost\nError: PASSED. "#)));
            assert!(shown.ends_with(&format!(" Replay with {command}")));
        }
    }

    #[test]
    fn only_an_absurd_refusal_is_cut() {
        let shown = |length| {
            let refused = super::super::controls::Error::Controls("r".repeat(length));
            format!("{:?}", Diagnostic(refused.into()))
        };

        let whole = 2048 - "invalid controls. ".len();
        assert!(shown(whole).ends_with('r'));
        assert!(shown(whole + 1).ends_with("r…"));
    }
}
