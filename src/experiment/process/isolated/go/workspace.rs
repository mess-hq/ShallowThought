//! Check the existing grant workspace without creating or repairing it.
//! A copied report needs neither directory to replay.

use rustix::fs::{Access, access};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::{Result, ensure};

pub(in crate::experiment) fn lab(home: &Path) -> Result<PathBuf> {
    let home = private(home)?;
    private(&home.join("go-boundary-v1"))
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
