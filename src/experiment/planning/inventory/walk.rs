//! Resolve every component relative to an open directory. Neither a path
//! supplied by a provider nor a replacement symlink can redirect the walk.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, open, openat, statat};

use super::{
    Frozen, MAX_DEPTH, MAX_FILE, MAX_FILES, MAX_PATH, MAX_READ, MAX_VISITS, allowed_name, text_file,
};

const READ: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

struct Walk<'a> {
    private: Vec<(u64, u64)>,
    visited: usize,
    read: usize,
    frozen: &'a mut Frozen,
}

impl Walk<'_> {
    fn directory(&self, parent: &File, name: &std::ffi::OsStr) -> io::Result<File> {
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

    fn visit(&mut self, dir: &File, prefix: &str, depth: usize) -> io::Result<()> {
        let mut names = Vec::new();

        for entry in Dir::read_from(dir)? {
            let entry = entry?;
            let name = entry.file_name();

            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }

            if self.visited == MAX_VISITS {
                self.frozen.inventory.limit_reached = true;
                break;
            }

            self.visited += 1;

            match name.to_str() {
                Ok(name) if allowed_name(name) && prefix.len() + name.len() <= MAX_PATH => {
                    names.push(name.to_owned());
                }
                _ => self.frozen.inventory.skipped += 1,
            }
        }

        names.sort_unstable();

        for name in names {
            if self.frozen.excerpts.len() == MAX_FILES || self.read == MAX_READ {
                self.frozen.inventory.limit_reached = true;
                break;
            }

            if !self.entry(dir, prefix, &name, depth).unwrap_or(false) {
                self.frozen.inventory.skipped += 1;
            }
        }

        Ok(())
    }

    fn entry(&mut self, dir: &File, prefix: &str, name: &str, depth: usize) -> io::Result<bool> {
        let info = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let path = format!("{prefix}{name}");

        match FileType::from_raw_mode(info.st_mode) {
            FileType::Directory if depth < MAX_DEPTH => {
                let child = self.directory(dir, name.as_ref())?;
                self.visit(&child, &format!("{path}/"), depth + 1)?;
                Ok(true)
            }
            FileType::RegularFile if text_file(name) && info.st_nlink == 1 => {
                let file = File::from(openat(dir, name, READ, Mode::empty())?);
                let meta = file.metadata()?;
                let limit = MAX_FILE.min(MAX_READ - self.read);

                if !meta.is_file() || meta.nlink() != 1 || meta.len() > limit as u64 {
                    return Ok(false);
                }

                let mut bytes = Vec::new();
                let result = file.take(limit as u64 + 1).read_to_end(&mut bytes);
                self.read += bytes.len().min(limit);
                result?;
                Ok(bytes.len() <= limit && self.frozen.add(path, &bytes))
            }
            _ => Ok(false),
        }
    }
}

pub(super) fn scan(
    root: &Path,
    expected: Option<&str>,
    private: &[&Path],
    frozen: &mut Frozen,
) -> io::Result<()> {
    let mut walk = Walk {
        private: Vec::new(),
        visited: 0,
        read: 0,
        frozen,
    };

    for path in private {
        match path.metadata() {
            Ok(m) => walk.private.push((m.dev(), m.ino())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }

    if !root.is_absolute() || root.parent().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    let mut dir = File::from(open("/", READ | OFlags::DIRECTORY, Mode::empty())?);

    for component in root.components().skip(1) {
        let Component::Normal(name) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };

        if super::sensitive_directory(name) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }

        dir = walk.directory(&dir, name)?;
    }

    let identity = crate::experiment::session::drafts::directory_id(&dir.metadata()?);

    if expected.is_some_and(|original| original != identity) {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    walk.visit(&dir, "", 0)
}
