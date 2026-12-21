//! Read the one baseline blob directly from a local commit. Neither the
//! checkout nor the index is an input. No checkout filters or fetches.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::{Error, invalid};
use crate::experiment::process::{Local, Status};

pub(super) fn baseline(
    source: &Path,
    revision: &str,
    name: &str,
    path: &OsStr,
) -> Result<Vec<u8>, Error> {
    crate::experiment::process::search_dirs(path)?;
    let bad = || {
        invalid(
            source,
            "assignment.revision",
            "supply a full local commit with a regular baseline file of at most 64 KiB",
        )
    };
    let cancel = AtomicBool::new(false);
    let mut local = Local::new(&cancel, Instant::now() + Duration::from_secs(5))?;
    let mut git = |args: &[&str]| {
        let mut command = Command::new("git");
        command
            .current_dir(source)
            .env_clear()
            .env("PATH", path)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "--git-dir=.git",
                "--no-replace-objects",
                "--literal-pathspecs",
            ])
            .args(args);
        let capture = local
            .command(&mut command)
            .map_err(|e| invalid(source, "git", e))?;

        if capture.status != Status::Exit(0) {
            return Err(bad());
        }

        Ok(capture.stdout)
    };

    if git(&["cat-file", "-t", revision])? != b"commit\n" {
        return Err(bad());
    }

    let entry = git(&["ls-tree", "-z", revision, "--", name])?;
    let entry = std::str::from_utf8(&entry).map_err(|_| bad())?;
    let (meta, found) = entry
        .strip_suffix('\0')
        .and_then(|s| s.split_once('\t'))
        .ok_or_else(bad)?;
    let oid = meta
        .strip_prefix("100644 blob ")
        .or_else(|| meta.strip_prefix("100755 blob "))
        .ok_or_else(bad)?;

    if found != name || oid.len() != revision.len() || !oid.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(bad());
    }

    git(&["cat-file", "blob", oid])
}
