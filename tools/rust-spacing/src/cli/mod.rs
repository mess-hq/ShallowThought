//! Arguments, dispatch and exit status of the `rust-spacing` command.
//!
//! Status 0 means no blocking gap, 1 means blocking gaps in changed code and
//! 2 means the check itself failed: bad usage, Git, unreadable input or a
//! parse failure. Findings go to stdout, the summary and errors to stderr.

mod summary;

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;

use crate::git::{GitError, Repo};
use crate::scope::{self, DiffError, FileChange};
use crate::{Report, check, patch};
use summary::Summary;

pub const USAGE: &str = "\
Usage: rust-spacing <check|fix> (--base <REV> | --all) [--show-skips]

Checks blank lines between Rust definitions (S001) and around standalone
control flow (S002), and reports types separated from their implementations
(A001, advisory). See docs/rust-style.md.

Commands:
  check   Print findings. With --base, S001 and S002 at changed boundaries block.
  fix     Print a unified diff that inserts the missing blank lines in scope.

Scope:
  --base <REV>   Compare the merge base of REV and HEAD with the working tree
                 (tracked files, staged and unstaged edits).
  --all          Every tracked Rust file. Findings are advisory.

Options:
  --show-skips   Also list candidates left to review (check only).
  -h, --help     Print this help.
  -V, --version  Print the version.

Exit status: 0 no blocking gap, 1 blocking gaps in changed code, 2 failure.";

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Check,
    Fix,
}

#[derive(Debug, PartialEq, Eq)]
enum Scope {
    All,
    Base(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    action: Action,
    scope: Scope,
    show_skips: bool,
}

/// One recognised argument.
#[derive(Debug)]
enum Arg {
    Action(Action),
    Scope(Scope),
    ShowSkips,
}

#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Run(Args),
    Help,
    Version,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("invalid diff from git: {0}")]
    Diff(#[from] DiffError),
    #[error("{path}: {source}")]
    Check {
        path: String,
        #[source]
        source: crate::Error,
    },
    #[error("cannot write output: {0}")]
    Output(#[from] io::Error),
}

/// One checked file.
struct Checked {
    path: String,
    text: String,
    report: Report,
}

/// Runs the command in `dir` and returns the exit status.
pub fn run(args: &[String], dir: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let status = match parse(args) {
        Ok(Parsed::Help) => writeln!(out, "{USAGE}").map(|()| 0),
        Ok(Parsed::Version) => {
            writeln!(out, "rust-spacing {}", env!("CARGO_PKG_VERSION")).map(|()| 0)
        }
        Ok(Parsed::Run(args)) => match execute(&args, dir, out, err) {
            Ok(status) => Ok(status),
            Err(failure) => writeln!(err, "rust-spacing: error: {failure}").map(|()| 2),
        },
        Err(usage) => writeln!(err, "rust-spacing: {usage}\n\n{USAGE}").map(|()| 2),
    };

    status.unwrap_or(2)
}

fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut action = None;
    let mut scope = None;
    let mut show_skips = false;
    let mut args = args.iter();

    while let Some(arg) = args.next() {
        let parsed = match arg.as_str() {
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            "check" => Arg::Action(Action::Check),
            "fix" => Arg::Action(Action::Fix),
            "--all" => Arg::Scope(Scope::All),
            "--base" => {
                let rev = args.next().ok_or("--base needs a revision")?;
                Arg::Scope(Scope::Base(rev.clone()))
            }
            "--show-skips" => Arg::ShowSkips,
            other => match other.strip_prefix("--base=") {
                Some(rev) => Arg::Scope(Scope::Base(rev.into())),
                None => return Err(format!("unexpected argument `{other}`")),
            },
        };

        match parsed {
            Arg::Action(found) if action.is_none() => action = Some(found),
            Arg::Action(_) => return Err("give exactly one command".into()),
            Arg::Scope(found) if scope.is_none() => scope = Some(found),
            Arg::Scope(_) => return Err("give exactly one of --base and --all".into()),
            Arg::ShowSkips => show_skips = true,
        }
    }

    let action = action.ok_or("missing command: check or fix")?;
    let scope = scope.ok_or("missing scope: --base <REV> or --all")?;

    if show_skips && action == Action::Fix {
        return Err("--show-skips applies to check only".into());
    }

    if matches!(&scope, Scope::Base(rev) if rev.is_empty() || rev.starts_with('-')) {
        return Err("--base needs a revision".into());
    }

    Ok(Parsed::Run(Args {
        action,
        scope,
        show_skips,
    }))
}

fn execute(
    args: &Args,
    dir: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let repo = Repo::discover(dir)?;
    let mut base = None;

    let files: BTreeMap<String, Option<FileChange>> = match &args.scope {
        Scope::All => repo
            .rust_files()?
            .into_iter()
            .map(|path| (path, None))
            .collect(),
        Scope::Base(revision) => {
            let comparison = repo.compare(revision)?;
            base = Some(comparison.base);
            let changed = scope::parse(&comparison.diff)?;
            changed
                .into_iter()
                .map(|(path, change)| (path, Some(change)))
                .collect()
        }
    };

    let mut checked = Vec::with_capacity(files.len());

    for (path, change) in files {
        let text = repo.read(&path)?;

        let report = check(&text).map_err(|source| Failure::Check {
            path: path.clone(),
            source,
        })?;

        let report = match &change {
            Some(change) => scope::select(report, change),
            None => report,
        };

        checked.push(Checked { path, text, report });
    }

    match args.action {
        Action::Check => findings(args, base.as_deref(), &checked, out, err),
        Action::Fix => fixes(&checked, out, err),
    }
}

fn findings(
    args: &Args,
    base: Option<&str>,
    checked: &[Checked],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    for file in checked {
        for finding in &file.report.findings {
            writeln!(
                out,
                "{}:{}: {} {}",
                file.path, finding.line, finding.rule, finding.message
            )?;
        }

        if args.show_skips {
            for skip in &file.report.skips {
                let rule = skip
                    .rule
                    .map_or("S001/S002".into(), |rule| rule.to_string());
                writeln!(
                    out,
                    "{}:{}: skip {rule} {}",
                    file.path, skip.line, skip.reason
                )?;
            }
        }
    }

    let summary = Summary::new(checked);

    match (&args.scope, base) {
        (Scope::Base(revision), Some(base)) => {
            summary.changed(revision, base, err)?;
            Ok(u8::from(summary.gaps() > 0))
        }
        _ => {
            summary.table(err)?;
            Ok(0)
        }
    }
}

fn fixes(checked: &[Checked], out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, Failure> {
    let mut diff = String::new();
    let mut inserted = 0;
    let mut files = 0;

    // Build the whole patch first so an error prints no partial patch.
    for file in checked {
        let gaps = file.report.gaps();

        let part = patch::unified_diff(&file.path, &file.text, &gaps).map_err(|source| {
            Failure::Check {
                path: file.path.clone(),
                source,
            }
        })?;

        if !part.is_empty() {
            files += 1;
            inserted += gaps.len();
            diff.push_str(&part);
        }
    }

    out.write_all(diff.as_bytes())?;
    writeln!(
        err,
        "rust-spacing: patch inserts {inserted} blank line(s) in {files} file(s)"
    )?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Result<Parsed, String> {
        parse(
            &text
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn arguments_need_one_command_and_one_scope() {
        assert_eq!(
            args("check --base origin/main"),
            Ok(Parsed::Run(Args {
                action: Action::Check,
                scope: Scope::Base("origin/main".into()),
                show_skips: false,
            }))
        );
        assert_eq!(
            args("fix --base=HEAD~1"),
            Ok(Parsed::Run(Args {
                action: Action::Fix,
                scope: Scope::Base("HEAD~1".into()),
                show_skips: false,
            }))
        );
        assert!(matches!(
            args("check --all --show-skips"),
            Ok(Parsed::Run(_))
        ));
        assert_eq!(args("check --all --help"), Ok(Parsed::Help));

        for bad in [
            "",
            "check",
            "--all",
            "check --all --base x",
            "check --base",
            "check --base --all",
            "check fix --all",
            "fix --all --show-skips",
            "check --all extra",
        ] {
            assert!(args(bad).is_err(), "{bad:?} accepted");
        }
    }

    #[test]
    fn usage_errors_exit_2_and_help_exits_0_on_stdout() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&["check".into()], Path::new("."), &mut out, &mut err);
        assert_eq!((status, out.is_empty()), (2, true));
        assert!(String::from_utf8(err).unwrap().contains("missing scope"));

        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&["--version".into()], Path::new("."), &mut out, &mut err);
        assert_eq!(status, 0);
        assert_eq!(String::from_utf8(out).unwrap(), "rust-spacing 0.1.0\n");
        assert!(err.is_empty());
    }
}
