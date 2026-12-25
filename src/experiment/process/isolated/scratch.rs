//! The files a phase may write, one for each launch. They count together,
//! because their limit covers the whole phase.

use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

/// Bytes written and the disk space behind them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Used {
    pub bytes: u64,
    pub allocated: u64,
}

#[derive(Debug)]
pub(super) struct Scratch {
    limit: u64,
    files: Vec<PathBuf>,
}

impl Scratch {
    pub fn new(limit: u64) -> Self {
        Self {
            limit,
            files: vec![],
        }
    }

    /// Add the one empty file that the next program may write.
    pub fn create(&mut self, path: PathBuf) -> io::Result<()> {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        self.files.push(path);
        Ok(())
    }

    pub fn used(&self) -> io::Result<Used> {
        /// What the block count of a file is measured in, on any file system.
        const BLOCK: u64 = 512;

        self.files.iter().try_fold(Used::default(), |used, path| {
            let meta = fs::symlink_metadata(path)?;
            Ok(Used {
                bytes: used.bytes + meta.len(),
                allocated: used.allocated + meta.blocks() * BLOCK,
            })
        })
    }

    /// What earlier launches left for the next one.
    pub fn left(&self) -> io::Result<u64> {
        Ok(self.limit.saturating_sub(self.used()?.bytes))
    }

    /// Whether more was written than the phase may keep. The kernel's own limit
    /// does not settle this. macOS compares it with the offset of a descriptor,
    /// and whatever is appended lands somewhere else.
    pub fn exceeded(&self) -> io::Result<bool> {
        Ok(self.used()?.bytes > self.limit)
    }
}
