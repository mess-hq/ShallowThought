//! Resolve every component relative to an open directory. Neither a path
//! supplied by a provider nor a replacement symlink can redirect the walk.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{AtFlags, Dir, FileType, Mode, openat, statat};

use super::{
    Frozen, MAX_DEPTH, MAX_FILE, MAX_FILES, MAX_PATH, MAX_READ, MAX_VISITS, allowed_name, text_file,
};

use super::root::{READ, Root};

struct Walk<'a> {
    root: &'a Root,
    visited: usize,
    read: usize,
    frozen: &'a mut Frozen,
}

impl Walk<'_> {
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
                let child = self.root.directory(dir, name.as_ref())?;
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
    let root = Root::open(root, expected, private)?;
    Walk {
        root: &root,
        visited: 0,
        read: 0,
        frozen,
    }
    .visit(&root.dir, "", 0)
}
