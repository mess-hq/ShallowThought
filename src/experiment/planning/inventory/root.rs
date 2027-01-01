//! The same directory and private-location checks for discovery and exact reads.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use rustix::fs::{AtFlags, FileType, Mode, OFlags, open, openat, statat};

use crate::experiment::session::drafts::directory_id;

pub(super) const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

pub(in crate::experiment::planning) struct Root {
    pub(super) dir: File,
    private: Vec<(u64, u64)>,
}

impl Root {
    pub fn open(root: &Path, expected: Option<&str>, private: &[&Path]) -> io::Result<Self> {
        if !root.is_absolute() || root.parent().is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }

        let mut tree = Self {
            dir: File::from(open("/", READ | OFlags::DIRECTORY, Mode::empty())?),
            private: Vec::new(),
        };

        for path in private {
            match path.metadata() {
                Ok(m) => tree.private.push((m.dev(), m.ino())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }

        for component in root.components().skip(1) {
            let Component::Normal(name) = component else {
                return Err(io::ErrorKind::InvalidInput.into());
            };

            if super::sensitive_directory(name) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }

            tree.dir = tree.directory(&tree.dir, name)?;
        }

        let identity = tree.identity()?;

        if expected.is_some_and(|original| original != identity) {
            return Err(io::ErrorKind::InvalidInput.into());
        }

        Ok(tree)
    }

    pub fn identity(&self) -> io::Result<String> {
        Ok(directory_id(&self.dir.metadata()?))
    }

    pub(super) fn directory(&self, parent: &File, name: &OsStr) -> io::Result<File> {
        let dir = File::from(openat(
            parent,
            name,
            READ | OFlags::DIRECTORY,
            Mode::empty(),
        )?);
        let meta = dir.metadata()?;

        if self.private.contains(&(meta.dev(), meta.ino())) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }

        Ok(dir)
    }

    /// No directory iteration or partial results. Check the actual opened
    /// file before reading, including a replacement after the initial stat.
    pub fn read(&self, path: &Path, limit: usize) -> io::Result<(String, Vec<u8>)> {
        let mut dir = self.dir.try_clone()?;
        let mut parts = path.components().peekable();

        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                return Err(io::ErrorKind::InvalidInput.into());
            };

            if parts.peek().is_none() {
                return read_file(&dir, name, limit);
            }

            dir = self.directory(&dir, name)?;
        }

        Err(io::ErrorKind::InvalidInput.into())
    }
}

fn read_file(dir: &File, name: &OsStr, limit: usize) -> io::Result<(String, Vec<u8>)> {
    let info = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;

    if FileType::from_raw_mode(info.st_mode) != FileType::RegularFile || info.st_nlink != 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    let file = File::from(openat(dir, name, READ, Mode::empty())?);
    let meta = file.metadata()?;

    if !meta.is_file()
        || meta.nlink() != 1
        || meta.len() > limit as u64
        || meta.dev() != info.st_dev as u64
        || meta.ino() != info.st_ino as u64
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    let mut bytes = Vec::new();
    (&file).take(limit as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;

    if bytes.len() as u64 != meta.len()
        || meta.len() != after.len()
        || after.nlink() != 1
        || meta.modified()? != after.modified()?
    {
        return Err(io::ErrorKind::InvalidData.into());
    }

    Ok((directory_id(&meta), bytes))
}
