//! The private result of one successful build. Holding the value is the only
//! way to run it. A digest or a recorded path opens nothing.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tempfile::TempDir;

use super::admission::{Pins, Refusal};
use super::toolchain::file_sha256;
use crate::experiment::private_dir;

/// What a sealed artifact stays bound to.
pub(super) struct Origin<'a> {
    pub build: &'a str,
    pub source_sha256: &'a str,
    pub pins: &'a Pins,
    pub owner: &'a Arc<()>,
}

pub(super) struct Artifact {
    build: String,
    source_sha256: String,
    sha256: String,
    pins: Pins,
    owner: Arc<()>,
    dir: TempDir,
}

impl Artifact {
    /// Copy the linked program out of scratch and hash the copy.
    pub fn seal(linked: &Path, home: &Path, origin: &Origin<'_>) -> io::Result<Self> {
        let meta = fs::symlink_metadata(linked)?;

        if !meta.is_file() || meta.len() == 0 {
            return Err(io::Error::other("the linker left no program"));
        }

        let dir = private_dir(home)?;
        let path = dir.path().join("artifact");
        fs::copy(linked, &path)?;
        // Only a disposable copy is ever executable.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
        Ok(Self {
            build: origin.build.into(),
            source_sha256: origin.source_sha256.into(),
            sha256: file_sha256(&path)?,
            pins: origin.pins.clone(),
            owner: Arc::clone(origin.owner),
            dir,
        })
    }

    pub fn build(&self) -> &str {
        &self.build
    }

    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("artifact")
    }

    /// Whether this handle came from the build the caller names, under the
    /// versions the caller still pins. The bytes are checked again at launch.
    pub fn admit(&self, wanted: &Origin<'_>, sha256: &str) -> Result<(), Refusal> {
        if !Arc::ptr_eq(&self.owner, wanted.owner) {
            Err(Refusal::Handle("another runner"))
        } else if self.build != wanted.build
            || self.source_sha256 != wanted.source_sha256
            || self.sha256 != sha256
        {
            Err(Refusal::Handle("another build"))
        } else if self.pins != *wanted.pins {
            Err(Refusal::Handle("other pinned versions"))
        } else {
            Ok(())
        }
    }

    /// An interrupted guard must retain the private copy until the captured
    /// prefix is durable. An explicit dispose still closes the directory.
    pub fn retain_on_drop(&mut self) {
        self.dir.disable_cleanup(true);
    }

    pub fn dispose(self) -> io::Result<()> {
        self.dir.close()
    }
}

impl fmt::Debug for Artifact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Artifact")
            .field("build", &self.build)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}
