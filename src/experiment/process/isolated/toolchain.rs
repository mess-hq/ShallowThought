//! A Go toolchain reduced to what one offline build needs: the compiler, the
//! linker and the standard library compiled ahead of time. Its identity covers
//! every file. The `go` command is absent because it would have to fork.

use std::collections::BTreeMap;
use std::ffi::OsString;
#[cfg(any(test, target_os = "linux"))]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(any(test, target_os = "linux"))]
use super::super::file_digest;
use crate::experiment::bundle::digest;

pub(super) const COMPILE: &str = "compile";
pub(super) const LINK: &str = "link";
/// Standard library archives, one per import path.
#[cfg(any(test, target_os = "linux"))]
pub(super) const LIBRARY: &str = "std";
#[cfg(any(test, target_os = "linux"))]
const VERSION: &str = "VERSION";

pub(super) const SOURCE: &str = "evaluator.go";
pub(super) const IMPORTS: &str = "importcfg";
pub(super) const OBJECT: &str = "main.a";
pub(super) const LINKED: &str = "linked";

/// Fixed arguments, relative to the phase directory. Part of the policy.
const COMPILE_ARGS: &[&str] = &[
    "-o",
    OBJECT,
    "-p",
    "main",
    "-complete",
    "-buildid",
    "",
    "-importcfg",
    IMPORTS,
    "-pack",
];
const LINK_ARGS: &[&str] = &[
    "-o",
    LINKED,
    "-importcfg",
    IMPORTS,
    "-buildmode=exe",
    "-buildid=",
    "-s",
    "-w",
    OBJECT,
];

#[cfg(any(test, target_os = "linux"))]
#[derive(Debug)]
pub(super) struct Toolchain {
    root: PathBuf,
    identity: String,
    digests: BTreeMap<PathBuf, String>,
}

#[cfg(any(test, target_os = "linux"))]
impl Toolchain {
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let digests = digests(&root)?;
        Ok(Self {
            identity: identify(&root, &digests)?,
            digests,
            root,
        })
    }

    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// Whether every file is still the one that was identified.
    pub fn intact(&self) -> io::Result<bool> {
        Ok(digests(&self.root)? == self.digests)
    }

    pub fn program(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// Empty for a file outside the identified set, which matches nothing.
    pub fn sha256(&self, name: &str) -> &str {
        self.digests.get(Path::new(name)).map_or("", String::as_str)
    }

    /// Relative names and bytes for independent review before a Linux trial.
    pub fn inventory(&self) -> &BTreeMap<PathBuf, String> {
        &self.digests
    }

    pub fn library(&self) -> PathBuf {
        self.root.join(LIBRARY)
    }

    /// Map each import path to its archive. Nothing else can be imported.
    #[cfg(test)]
    pub fn imports(&self) -> io::Result<String> {
        let library = self.library();
        let mut config = String::new();

        for file in files(&library)? {
            let archive = library.join(&file);
            let (Some(package), Some(archive)) = (
                file.to_str().and_then(|file| file.strip_suffix(".a")),
                archive.to_str(),
            ) else {
                return Err(io::Error::other("unexpected standard library file"));
            };
            config.push_str(&format!("packagefile {package}={archive}\n"));
        }

        Ok(config)
    }
}

pub(super) fn confined_args(tool: &str) -> Vec<String> {
    let mut args = if tool == COMPILE {
        compile_args(Path::new("/input"))
    } else {
        link_args()
    };

    for arg in &mut args {
        if arg == IMPORTS || arg == SOURCE {
            *arg = Path::new("/input").join(&arg).into_os_string();
        }
    }

    args.into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

pub(super) fn compile_args(phase: &Path) -> Vec<OsString> {
    // Keep the private directory out of the program and its panics.
    let mut trim = phase.as_os_str().to_owned();
    trim.push("=>.");
    let mut args: Vec<_> = COMPILE_ARGS.iter().map(OsString::from).collect();
    args.extend(["-trimpath".into(), trim, SOURCE.into()]);
    args
}

pub(super) fn link_args() -> Vec<OsString> {
    LINK_ARGS.iter().map(OsString::from).collect()
}

/// The arguments of both steps as text, for the policy fingerprint.
#[cfg(test)]
pub(super) fn recipe() -> String {
    let compile = compile_args(Path::new("<phase>"));
    format!("{compile:?}\n{:?}\n", link_args())
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn file_sha256(path: &Path) -> io::Result<String> {
    let digest = file_digest(path.to_owned())?;
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(any(test, target_os = "linux"))]
fn digests(root: &Path) -> io::Result<BTreeMap<PathBuf, String>> {
    files(root)?
        .into_iter()
        .map(|file| {
            let sha256 = file_sha256(&root.join(&file))?;
            Ok((file, sha256))
        })
        .collect()
}

#[cfg(any(test, target_os = "linux"))]
fn identify(root: &Path, digests: &BTreeMap<PathBuf, String>) -> io::Result<String> {
    let version = fs::read_to_string(root.join(VERSION))?;
    fingerprint(&version, digests)
}

pub(super) fn fingerprint(
    version: &str,
    digests: &BTreeMap<PathBuf, String>,
) -> io::Result<String> {
    let mut listing = String::new();

    for (file, sha256) in digests {
        let name = file
            .to_str()
            .ok_or_else(|| io::Error::other("unexpected toolchain file name"))?;
        listing.push_str(&format!("{sha256} {name}\n"));
    }

    Ok(format!(
        "{}+sha256.{}",
        version.trim_end(),
        digest(listing.as_bytes())
    ))
}

// Every regular file below a directory in byte order. A link could lead out
// of the pinned tree, so it is an error.
#[cfg(any(test, target_os = "linux"))]
fn files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];

    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let path = dir.join(entry.file_name());
            let kind = entry.file_type()?;

            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                found.push(path);
            } else {
                return Err(io::Error::other("unexpected link in the toolchain"));
            }
        }
    }

    found.sort();
    Ok(found)
}
