//! Check the existing grant workspace. Only a new claim gets a directory.
//! A copied report needs neither directory to replay.

use rustix::fs::{Access, access};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Child;

use super::{Error, Result, ensure};

pub(in crate::experiment) fn lab(home: &Path) -> Result<PathBuf> {
    let home = private(home)?;
    private(&home.join("go-boundary-v1"))
}

/// Before spawn returns a child, neither a guard nor a phase exists for
/// this attempt. Never remove a competing directory or a partial reservation.
/// The caller must own the returned child before any channel write.
pub(in crate::experiment) fn open_guard(
    dir: &Path,
    spawn: impl FnOnce(&Path) -> Result<(UnixStream, Child)>,
) -> Result<(UnixStream, Child)> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(dir)
        .map_err(|_| Error::Unsent)?;
    spawn(dir).map_err(|_| Error::Unsent)
}

pub(in crate::experiment) fn private(lab: &Path) -> Result<PathBuf> {
    let root = lab.canonicalize()?;
    let meta = fs::symlink_metadata(lab)?;
    ensure(
        root == lab
            && meta.is_dir()
            && meta.mode() & 0o777 == 0o700
            && access(lab, Access::READ_OK | Access::WRITE_OK | Access::EXEC_OK).is_ok()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && root.to_str().is_some_and(|p| {
                p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
            }),
    )?;
    Ok(root)
}
