//! One private operator file as a person last saw it. Its absence is also a
//! state that a preview can show and a concurrent writer can end.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use super::{Environment, Error, FILE, invalid};
use crate::experiment::{
    bundle::{digest, read},
    definition::DEFINITION_LIMIT,
    service::{self, HomeAccess},
};

#[derive(Clone)]
pub(super) struct Original {
    file: PathBuf,
    /// Unset if there was no file. Only setup starts from that state.
    hash: Option<String>,
}

impl Original {
    pub fn load(home: &Path) -> Result<(Self, Environment), Error> {
        let dir =
            service::home_at(home, HomeAccess::Settings)?.ok_or(Error::EnvironmentRequired)?;
        let file = dir.join(FILE);
        let (env, hash) = Environment::read(&file)?;
        let hash = Some(hash);
        Ok((Self { file, hash }, env))
    }

    /// Like [`Self::load`], but an absent file or home starts empty. An
    /// unusable one stays an error, so nothing can replace it by mistake.
    pub fn open(home: &Path) -> Result<(Self, Environment), Error> {
        if !Self::absent(home)? {
            return Self::load(home);
        }

        let file = home.join(FILE);
        Ok((Self { file, hash: None }, Environment::empty()))
    }

    /// Inspect the entry itself. A dangling link is present and unusable.
    pub fn absent(home: &Path) -> Result<bool, Error> {
        let Some(dir) = service::home_at(home, HomeAccess::Settings)? else {
            return Ok(true);
        };

        match dir.join(FILE).symlink_metadata() {
            Ok(_) => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(e.into()),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn exists(&self) -> bool {
        self.hash.is_some()
    }

    /// Empty for an absent file, which no grant accepts as a digest.
    pub fn digest(&self) -> &str {
        self.hash.as_deref().unwrap_or_default()
    }

    /// The exact text that was previewed, or a refusal if it has changed.
    pub fn text(&self) -> Result<String, Error> {
        let Some(hash) = &self.hash else {
            return Ok(Environment::EMPTY.into());
        };
        let dir = self.dir()?;

        if service::home_at(dir, HomeAccess::Settings)?.as_deref() != Some(dir) {
            return Err(cannot_edit());
        }

        let bytes = read(&self.file, DEFINITION_LIMIT)?;

        if digest(&bytes) != *hash {
            return Err(changed());
        }

        String::from_utf8(bytes).map_err(|_| cannot_edit())
    }

    /// Returns whether anything was written. Work already requested binds
    /// these bytes, so saving the same ones again must leave them alone.
    pub fn publish(&self, text: &str) -> Result<bool, Error> {
        self.publish_checked(text, || Ok(()))
    }

    pub fn publish_checked(
        &self,
        text: &str,
        check: impl FnOnce() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        if !self.exists() {
            return self.create(text, check);
        }

        if self.text()? == text {
            return Ok(false);
        }

        let staged = stage(self.dir()?, text)?;

        // An owner locks the directory for its whole life, so waiting for
        // that would never end. A writer that waited on a replaced file
        // reads the new bytes at this path and refuses.
        let lock = File::open(&self.file)?;
        lock.lock()?;
        self.text()?;
        // A writer may have waited while a selected installation changed.
        check()?;
        staged.persist(&self.file).map_err(|e| e.error)?;
        Ok(true)
    }

    // The home appears only now, after the person confirmed. There is no file
    // to lock yet, so the filesystem picks one of two concurrent creators.
    fn create(&self, text: &str, check: impl FnOnce() -> Result<(), Error>) -> Result<bool, Error> {
        let dir = service::home_at(self.dir()?, HomeAccess::Manage)?.ok_or_else(cannot_edit)?;
        let staged = stage(&dir, text)?;
        check()?;
        staged
            .persist_noclobber(dir.join(FILE))
            .map_err(|e| match e.error.kind() {
                io::ErrorKind::AlreadyExists => changed(),
                _ => e.error.into(),
            })?;
        Ok(true)
    }

    fn dir(&self) -> Result<&Path, Error> {
        self.file.parent().ok_or_else(cannot_edit)
    }
}

fn stage(dir: &Path, text: &str) -> Result<NamedTempFile, Error> {
    let mut staged = NamedTempFile::new_in(dir)?;
    staged.write_all(text.as_bytes())?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn changed() -> Error {
    invalid("private environment.toml changed. Preview again")
}

pub(super) fn cannot_edit() -> Error {
    invalid("cannot safely update the private environment.toml")
}
