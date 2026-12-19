//! Command-line interface: argument parsing and command dispatch.
//!
//! [`run`] takes its arguments and output streams explicitly so that every
//! command can be tested in-process without spawning the binary.

use std::ffi::OsString;
use std::io::{self, Write};

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

/// Successful run.
pub const EXIT_OK: i32 = 0;
/// The command failed at runtime.
pub const EXIT_ERROR: i32 = 1;
/// The command line could not be parsed.
pub const EXIT_USAGE: i32 = 2;

/// Build metadata reported by `shallowthought version`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Version {
    /// Package version (`CARGO_PKG_VERSION`).
    pub version: String,
    /// Git commit the binary was built from; empty when unknown.
    pub commit: String,
    /// Commit date (`YYYY-MM-DD`); empty when unknown.
    pub date: String,
    /// Compiler that built the binary, e.g. `rustc 1.100.1`; empty when unknown.
    pub rustc: String,
}

impl Version {
    /// One-line, human-readable description of the build.
    pub fn render(&self) -> String {
        let mut line = format!("shallowthought {}", self.version);
        let commit: String = self.commit.chars().take(12).collect();
        let details: Vec<&str> = [commit.as_str(), self.date.as_str(), self.rustc.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if !details.is_empty() {
            line.push_str(" (");
            line.push_str(&details.join(", "));
            line.push(')');
        }
        line
    }
}

/// Errors a command can fail with at runtime.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Writing to the output stream failed.
    #[error("cannot write output: {0}")]
    Output(#[from] io::Error),
}

#[derive(Debug, Parser)]
#[command(
    name = "shallowthought",
    about = "The second greatest computer of all time.",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print version and build information.
    Version,
}

/// Parses `args` (including the program name), runs the command and returns
/// the process exit status.
pub fn run<I, T>(args: I, version: &Version, out: &mut impl Write, err: &mut impl Write) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => return usage(&error, out, err),
    };
    match execute(cli.command, version, out) {
        Ok(()) => EXIT_OK,
        Err(error) => {
            let _ = writeln!(err, "shallowthought: {error}");
            EXIT_ERROR
        }
    }
}

fn execute(command: Command, version: &Version, out: &mut impl Write) -> Result<(), Error> {
    match command {
        Command::Version => writeln!(out, "{}", version.render())?,
    }
    Ok(())
}

/// Reports a parse result that is not a command: help goes to `out` with
/// success, anything else to `err` as a usage error.
fn usage(error: &clap::Error, out: &mut impl Write, err: &mut impl Write) -> i32 {
    let text = error.render().to_string();
    match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            if write!(out, "{text}").is_err() {
                return EXIT_ERROR;
            }
            EXIT_OK
        }
        _ => {
            let _ = write!(err, "{text}");
            EXIT_USAGE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> Version {
        Version {
            version: "1.2.3".into(),
            commit: "0123456789abcdef0123".into(),
            date: "2026-12-19".into(),
            rustc: "rustc 1.100.1".into(),
        }
    }

    fn call(args: &[&str]) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let argv = std::iter::once("shallowthought").chain(args.iter().copied());
        let code = run(argv, &version(), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn version_prints_build_metadata() {
        let (code, out, err) = call(&["version"]);
        assert_eq!(code, EXIT_OK);
        assert_eq!(
            out,
            "shallowthought 1.2.3 (0123456789ab, 2026-12-19, rustc 1.100.1)\n"
        );
        assert!(err.is_empty());
    }

    #[test]
    fn version_omits_unknown_metadata() {
        let bare = Version {
            version: "1.2.3".into(),
            ..Version::default()
        };
        assert_eq!(bare.render(), "shallowthought 1.2.3");
    }

    #[test]
    fn help_goes_to_stdout_and_succeeds() {
        let (code, out, err) = call(&["--help"]);
        assert_eq!(code, EXIT_OK);
        assert!(out.contains("Usage:"), "{out}");
        assert!(err.is_empty());
    }

    #[test]
    fn unknown_flag_is_a_usage_error() {
        let (code, out, err) = call(&["--no-such-flag"]);
        assert_eq!(code, EXIT_USAGE);
        assert!(out.is_empty());
        assert!(err.contains("--no-such-flag"), "{err}");
    }

    #[test]
    fn missing_command_is_a_usage_error() {
        let (code, out, err) = call(&[]);
        assert_eq!(code, EXIT_USAGE);
        assert!(out.is_empty());
        assert!(err.contains("Usage:"), "{err}");
    }

    #[test]
    fn write_failure_is_a_runtime_error() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("closed"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut err = Vec::new();
        let code = run(
            ["shallowthought", "version"],
            &version(),
            &mut Broken,
            &mut err,
        );
        assert_eq!(code, EXIT_ERROR);
        assert!(
            String::from_utf8(err)
                .unwrap()
                .contains("cannot write output")
        );
    }
}
