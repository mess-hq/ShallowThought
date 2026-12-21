//! The only module that runs Git. It names the files to check and the diff
//! that limits a comparison, and reads files from the working tree.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("cannot run git: {0}")]
    Spawn(#[source] io::Error),
    #[error("`git {command}` failed ({status}): {stderr}")]
    Failed {
        command: String,
        status: String,
        stderr: String,
    },
    #[error(
        "comparison revision `{0}` is not a commit in this repository; fetch it or name an existing revision"
    )]
    MissingRevision(String),
    #[error(
        "`{0}` and HEAD share no history here; fetch more history (for example `git fetch --deepen=50`)"
    )]
    NoMergeBase(String),
    #[error("git printed a path or diff that is not UTF-8")]
    NotUtf8,
    #[error("cannot read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not UTF-8")]
    NotUtf8File { path: String },
}

/// A Git work tree, addressed by its top-level directory.
#[derive(Debug)]
pub struct Repo {
    root: PathBuf,
}

impl Repo {
    pub fn discover(dir: &Path) -> Result<Repo, GitError> {
        let root = git(dir, &["rev-parse", "--show-toplevel"])?;

        Ok(Repo {
            root: PathBuf::from(root.trim_end_matches('\n')),
        })
    }

    /// Tracked Rust files, repository-relative and sorted.
    pub fn rust_files(&self) -> Result<Vec<String>, GitError> {
        let listed = git(&self.root, &["ls-files", "-z", "--", "*.rs"])?;
        let mut paths: Vec<String> = listed
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect();
        paths.sort();
        Ok(paths)
    }

    /// Compares the merge base of `revision` and HEAD with the working
    /// tree, so staged and unstaged edits to tracked files count. Untracked
    /// files are left out.
    pub fn compare(&self, revision: &str) -> Result<Comparison, GitError> {
        let commit = format!("{revision}^{{commit}}");

        let verified = git(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &commit,
            ],
        )
        .map_err(|error| match error {
            GitError::Failed { .. } => GitError::MissingRevision(revision.into()),
            other => other,
        })?;

        let base = git(&self.root, &["merge-base", verified.trim(), "HEAD"])
            .map_err(|error| match error {
                GitError::Failed { .. } => GitError::NoMergeBase(revision.into()),
                other => other,
            })?
            .trim()
            .to_owned();

        // Pin every option that user configuration could otherwise change.
        // `--text` keeps hunks for a Rust file Git would call binary, such as
        // one with a NUL in a literal or a `-diff` attribute. A binary
        // section has no hunks, so the file would drop out of the check.
        let diff = git(
            &self.root,
            &[
                "--no-optional-locks",
                "-c",
                "core.quotePath=false",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--text",
                "--no-color",
                "--no-relative",
                "--unified=0",
                "--find-renames",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--diff-filter=d",
                &base,
                "--",
                "*.rs",
            ],
        )?;

        Ok(Comparison { base, diff })
    }

    pub fn read(&self, path: &str) -> Result<String, GitError> {
        let bytes = fs::read(self.root.join(path)).map_err(|source| GitError::Read {
            path: path.into(),
            source,
        })?;

        String::from_utf8(bytes).map_err(|_| GitError::NotUtf8File { path: path.into() })
    }
}

/// The changes to check against a comparison revision.
#[derive(Debug)]
pub struct Comparison {
    /// The merge base of the revision and HEAD.
    pub base: String,
    /// The unified diff from the merge base to the working tree.
    pub diff: String,
}

fn git(dir: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(GitError::Spawn)?;

    if !output.status.success() {
        return Err(GitError::Failed {
            command: args.join(" "),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }

    String::from_utf8(output.stdout).map_err(|_| GitError::NotUtf8)
}
