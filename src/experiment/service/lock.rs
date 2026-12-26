//! The lock on a private home. Its owner holds it exclusively for its whole
//! life, and everything else learns from a shared attempt whether one exists.

use std::fs::{File, TryLockError};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::Error;

/// Proof that this process is the only execution owner of a private home.
/// A write that assumes no other owner takes it instead of a bare path.
pub(in crate::experiment) struct HomeLock {
    dir: PathBuf,
    file: File,
}

impl HomeLock {
    pub(super) fn acquire(dir: &Path) -> Result<Option<Self>, Error> {
        let file = File::open(dir)?;

        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                dir: dir.into(),
                file,
            })),
            // Another candidate won or an offline reader still holds a snapshot.
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub(in crate::experiment) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(in crate::experiment) fn current(&self) -> bool {
        let Ok(held) = self.file.metadata() else {
            return false;
        };

        self.dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == (held.dev(), held.ino()))
    }

    #[cfg(test)]
    pub(in crate::experiment) fn held(dir: &Path) -> Self {
        Self::try_hold(dir).unwrap()
    }

    #[cfg(test)]
    pub(in crate::experiment) fn try_hold(dir: &Path) -> Option<Self> {
        Self::acquire(dir).unwrap()
    }
}

// An owner holds the home exclusively for its whole life. A free shared
// lock therefore means there is none, and keeping it holds a snapshot.
pub(super) fn unowned(dir: &Path) -> Result<Option<File>, Error> {
    let lock = File::open(dir)?;

    match lock.try_lock_shared() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Whether no owner holds this private home right now.
pub(in crate::experiment) fn owner_absent(dir: &Path) -> Result<bool, Error> {
    Ok(unowned(dir)?.is_some())
}
