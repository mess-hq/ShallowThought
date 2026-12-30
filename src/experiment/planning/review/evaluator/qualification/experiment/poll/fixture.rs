//! Reconstruct the exact mkfixture tree without invoking any project tool.
//! Visits are in byte order. Do not include atime, which the scans may change.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};

use sha2::{Digest, Sha256};

use super::*;

struct Walk {
    device: u64,
    hash: Sha256,
    allocated: u64,
}

impl Walk {
    fn visit(&mut self, path: &Path, name: &str, depth: u8) -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        check(meta.is_dir() && meta.mode() & 0o7777 == 0o500 && meta.len() == 4096)?;
        self.record(name, &meta)?;
        let expected = if depth == 0 { 5 } else { 13 };
        let entries = fs::read_dir(path)?
            .take(expected + 1)
            .collect::<io::Result<Vec<_>>>()?;
        check(entries.len() == expected)?;

        if depth != 0 {
            for i in 0..8 {
                self.visit(
                    &path.join(format!("d{i}")),
                    &format!("{name}/d{i}"),
                    depth - 1,
                )?;
            }
        }

        for i in 0..5 {
            let file = path.join(format!("f{i}"));
            let meta = fs::symlink_metadata(&file)?;
            check(
                meta.is_file()
                    && meta.mode() & 0o7777 == 0o400
                    && meta.nlink() == 1
                    && meta.len() == 5,
            )?;
            self.record(&format!("{name}/f{i}"), &meta)?;
            check(collector::read(&file, 5)? == b"sweep")?;
        }

        Ok(())
    }

    fn record(&mut self, name: &str, m: &Metadata) -> io::Result<()> {
        check(m.dev() == self.device && m.uid() == rustix::process::geteuid().as_raw())?;
        self.allocated = self
            .allocated
            .checked_add(
                m.blocks()
                    .checked_mul(512)
                    .ok_or_else(|| io::Error::other("block count overflow"))?,
            )
            .ok_or_else(|| io::Error::other("allocation overflow"))?;
        self.hash.update(format!(
            "{} {} {} {} {} {} {} {} {} {} {}\n",
            name,
            m.dev(),
            m.ino(),
            m.mode(),
            m.nlink(),
            m.size(),
            m.blocks(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec()
        ));
        Ok(())
    }
}

pub(super) fn verify(root: &Path, setup: &Setup) -> io::Result<(u64, u64)> {
    let meta = root_identity(root, setup)?;
    check(ext4(meta.dev()))?;
    let mut walk = Walk {
        device: meta.dev(),
        hash: Sha256::new(),
        allocated: 0,
    };
    walk.visit(root, "", 5)?;
    let sha: String = walk
        .hash
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    check(sha == setup.tree_sha256 && walk.allocated == setup.expected_bytes)?;
    Ok((meta.dev(), meta.ino()))
}

pub(super) fn root_identity(root: &Path, setup: &Setup) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(root)?;
    check(
        root.is_absolute()
            && root.to_str().is_some()
            && fs::canonicalize(root)? == root
            && digest(root.as_os_str().as_bytes()) == setup.root_sha256
            && meta.is_dir()
            && meta.mode() & 0o7777 == 0o500
            && meta.uid() == rustix::process::geteuid().as_raw(),
    )?;
    Ok(meta)
}

#[cfg(target_os = "linux")]
fn ext4(dev: u64) -> bool {
    let id = format!("{}:{}", rustix::fs::major(dev), rustix::fs::minor(dev));
    fs::read_to_string("/proc/self/mountinfo").is_ok_and(|mounts| {
        mounts.lines().any(|line| {
            line.split_whitespace().nth(2) == Some(id.as_str()) && line.contains(" - ext4 ")
        })
    })
}

#[cfg(not(target_os = "linux"))]
fn ext4(_: u64) -> bool {
    false
}

fn check(ok: bool) -> io::Result<()> {
    ok.then_some(())
        .ok_or_else(|| io::Error::other("fixture changed or unsupported"))
}
