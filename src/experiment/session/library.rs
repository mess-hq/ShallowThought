//! Reusable copies of a question. Files are added only after the person has
//! confirmed the destination, and an existing file always wins.

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, Mode, OFlags, RenameFlags, mkdirat, open, openat, renameat_with, unlinkat,
};
use rustix::io::Errno;

use super::super::plan::valid_name;
use super::super::service::{self, HomeAccess};
use super::super::store;
use super::{Brief, Draft, Drafts, Error, invalid};
use crate::experiment::definition::agents::{Selection, Stored};

// Bound the work of listing a directory that holds other definitions.
const LISTED: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shelf {
    Project,
    Personal,
}

impl Shelf {
    pub fn folder(self) -> &'static str {
        match self {
            Self::Project => "research",
            Self::Personal => "investigations",
        }
    }
}

pub(super) enum Export {
    Saved,
    /// The name is in use. The existing file is unchanged.
    Taken,
}

pub(super) struct Entry {
    pub name: String,
    pub shelf: Shelf,
    pub path: PathBuf,
    pub brief: Brief,
}

/// One export of the exact draft and agent selection under review.
/// Dropping it leaves both shelves untouched. Reopening the files also
/// detects edits that restored the same text at a different revision.
pub(super) struct Preview {
    pub definition: String,
    draft: Draft,
    library: Library,
    shelf: Shelf,
    name: String,
    settings: Stored,
}

impl Preview {
    pub fn save(self) -> Result<PathBuf, Error> {
        if self.library.settings(&self.draft)? != self.settings {
            return Err(invalid("agent settings changed"));
        }

        match self
            .library
            .export(self.shelf, &self.name, &self.definition)?
        {
            Export::Saved => self.library.destination(self.shelf, &self.name),
            Export::Taken => Err(invalid("destination already exists")),
        }
    }
}

/// The two directories that can hold reusable questions.
pub(super) struct Library {
    pub project: Option<PathBuf>,
    pub home: PathBuf,
}

impl Library {
    pub fn preview(self, draft: &Draft, shelf: Shelf, name: String) -> Result<Preview, Error> {
        let settings = self.settings(draft)?;
        let definition = draft.brief.portable(settings.selection.as_ref())?;

        if self.destination(shelf, &name)?.symlink_metadata().is_ok() {
            return Err(invalid("destination already exists"));
        }

        Ok(Preview {
            draft: draft.clone(),
            library: self,
            shelf,
            name,
            settings,
            definition,
        })
    }

    fn settings(&self, draft: &Draft) -> Result<Stored, Error> {
        let drafts = Drafts::new(self.home.clone());
        let mut db = drafts.history()?.ok_or_else(|| invalid("missing drafts"))?;
        let tx = db.transaction()?;

        if super::drafts::read(&tx, &draft.id)?.as_ref() != Some(draft) {
            return Err(invalid("draft revision changed"));
        }

        let mut stored = Stored::read(&tx, &draft.id)?;
        stored.selection = Selection::initial(&self.home, stored.selection.as_ref());
        Ok(stored)
    }

    /// Where a copy would go. Fails if there is no directory to put it in.
    pub fn destination(&self, shelf: Shelf, name: &str) -> Result<PathBuf, Error> {
        if !valid_name(name) {
            return Err(invalid(
                "use 1–64 lowercase letters, digits, '_' or '-', starting with a letter",
            ));
        }

        let root = match shelf {
            Shelf::Project => self
                .project
                .as_ref()
                .ok_or_else(|| invalid("the current directory is unavailable"))?,
            Shelf::Personal => &self.home,
        };

        Ok(root.join(shelf.folder()).join(format!("{name}.toml")))
    }

    pub fn export(&self, shelf: Shelf, name: &str, definition: &str) -> Result<Export, Error> {
        let path = self.destination(shelf, name)?;

        // A project file follows the umask like any other source file.
        let (folder, file) = match shelf {
            Shelf::Project => (0o777, 0o666),
            Shelf::Personal => {
                service::home_at(&self.home, HomeAccess::Manage)?;
                (0o700, 0o600)
            }
        };

        let root = path
            .ancestors()
            .nth(2)
            .ok_or_else(|| invalid("the destination has no directory"))?;

        let failed = |reason: &dyn std::fmt::Display| {
            invalid(format!("cannot save {}: {reason}", path.display()))
        };

        let folder = open_folder(root, shelf.folder(), Mode::from_raw_mode(folder)).map_err(
            |e| match e {
                Errno::NOTDIR | Errno::LOOP | Errno::MLINK => failed(&format!(
                    "{} is a link or a file. Use a real directory",
                    shelf.folder()
                )),
                e => failed(&e),
            },
        )?;
        place(
            &folder,
            &format!("{name}.toml"),
            definition.as_bytes(),
            Mode::from_raw_mode(file),
        )
        .map_err(|e| failed(&e))
    }

    /// Readable questions by name, then the number of other TOML files.
    pub fn entries(&self) -> (Vec<Entry>, usize) {
        let mut entries = Vec::new();
        let mut others = 0;

        for shelf in [Shelf::Project, Shelf::Personal] {
            for name in self.names(shelf) {
                let Ok(path) = self.destination(shelf, &name) else {
                    continue;
                };

                match Brief::read(&path) {
                    Ok((brief, _)) => entries.push(Entry {
                        name,
                        shelf,
                        path,
                        brief,
                    }),
                    Err(_) => others += 1,
                }
            }
        }

        (entries, others)
    }

    /// Every file with this name, readable or not.
    pub fn named(&self, name: &str) -> Vec<(Shelf, PathBuf)> {
        [Shelf::Project, Shelf::Personal]
            .into_iter()
            .filter_map(|shelf| {
                self.folder(shelf)?;
                let path = self.destination(shelf, name).ok()?;
                path.symlink_metadata().ok()?;
                Some((shelf, path))
            })
            .collect()
    }

    // Look in one directory and never below it. A link could lead anywhere.
    fn folder(&self, shelf: Shelf) -> Option<PathBuf> {
        let root = match shelf {
            Shelf::Project => self.project.clone()?,
            Shelf::Personal => service::home_at(&self.home, HomeAccess::Inspect).ok()??,
        };

        let folder = root.join(shelf.folder());
        folder
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_dir())
            .then_some(folder)
    }

    fn names(&self, shelf: Shelf) -> Vec<String> {
        let Some(files) = self.folder(shelf).and_then(|dir| dir.read_dir().ok()) else {
            return Vec::new();
        };
        let mut names: Vec<_> = files
            .filter_map(|file| {
                let name = file.ok()?.file_name();
                let name = name.to_str()?.strip_suffix(".toml")?;
                valid_name(name).then(|| name.to_owned())
            })
            .collect();
        names.sort();
        names.truncate(LISTED);
        names
    }
}

// Hold the directory open so that replacing it with a link between the check
// and the write cannot redirect the file.
fn open_folder(root: &Path, name: &str, mode: Mode) -> Result<OwnedFd, Errno> {
    let directory = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let root = open(root, directory, Mode::empty())?;

    match mkdirat(&root, name, mode) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(e) => return Err(e),
    }

    openat(&root, name, directory | OFlags::NOFOLLOW, Mode::empty())
}

// Readers see the whole file or none of it, and never a replaced one.
fn place(folder: &OwnedFd, name: &str, bytes: &[u8], mode: Mode) -> io::Result<Export> {
    let staged = format!(
        ".tho-{}-{}.tmp",
        std::process::id(),
        store::now_ms().map_err(io::Error::other)?
    );
    let mut file = File::from(openat(
        folder,
        &*staged,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        mode,
    )?);
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            Ok(renameat_with(
                folder,
                &*staged,
                folder,
                name,
                RenameFlags::NOREPLACE,
            )?)
        });

    let Err(error) = result else {
        return Ok(Export::Saved);
    };
    let _ = unlinkat(folder, &*staged, AtFlags::empty());

    if error.kind() == io::ErrorKind::AlreadyExists {
        return Ok(Export::Taken);
    }

    Err(error)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    struct Lab {
        root: tempfile::TempDir,
        library: Library,
    }

    impl Lab {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let project = root.path().join("project");
            fs::create_dir(&project).unwrap();
            Self {
                library: Library {
                    project: Some(project),
                    home: root.path().join("home"),
                },
                root,
            }
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = self
                .root
                .path()
                .join("project/research")
                .read_dir()
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    fn definition(question: &str) -> String {
        Brief::new(question, None, false)
            .unwrap()
            .definition()
            .unwrap()
    }

    #[test]
    fn a_copy_never_replaces_an_existing_name_on_either_shelf() {
        let lab = Lab::new();
        let library = &lab.library;
        let (first, second) = (definition("first"), definition("second"));

        for shelf in [Shelf::Project, Shelf::Personal] {
            let path = library.destination(shelf, "same").unwrap();
            assert!(matches!(
                library.export(shelf, "same", &first),
                Ok(Export::Saved)
            ));
            assert!(matches!(
                library.export(shelf, "same", &second),
                Ok(Export::Taken)
            ));
            assert_eq!(fs::read_to_string(path).unwrap(), first);
        }

        // A dangling link also counts as an existing name.
        let research = lab.root.path().join("project/research");
        symlink("missing", research.join("link.toml")).unwrap();
        assert!(matches!(
            library.export(Shelf::Project, "link", &first),
            Ok(Export::Taken)
        ));
        assert_eq!(lab.names(), ["link.toml", "same.toml"]);
        assert_eq!(library.named("same").len(), 2);
        let private = lab.root.path().join("home/investigations");
        assert_eq!(
            private.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            private
                .join("same.toml")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    #[test]
    fn unsafe_names_and_destinations_are_refused_before_a_write() {
        let lab = Lab::new();
        let text = definition("first");

        for name in ["", "../up", "a/b", ".hidden", "Upper", "a.toml", "-x"] {
            assert!(lab.library.export(Shelf::Project, name, &text).is_err());
        }

        assert!(!lab.root.path().join("project/research").exists());
        let outside = lab.root.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let research = lab.root.path().join("project/research");
        symlink(&outside, &research).unwrap();
        fs::write(outside.join("theirs.toml"), &text).unwrap();

        let refused = |expected: &str| {
            let Err(error) = lab.library.export(Shelf::Project, "mine", &text) else {
                panic!("saved through an unsafe destination");
            };
            assert!(error.to_string().contains(expected), "{error}");
        };

        refused("real directory");
        assert!(lab.library.entries().0.is_empty());
        assert!(lab.library.named("theirs").is_empty());
        assert_eq!(outside.read_dir().unwrap().count(), 1);
        fs::remove_file(&research).unwrap();
        fs::write(&research, "a file").unwrap();
        refused("real directory");
        assert_eq!(fs::read_to_string(&research).unwrap(), "a file");
        fs::remove_file(&research).unwrap();

        fs::create_dir(&research).unwrap();
        fs::set_permissions(&research, fs::Permissions::from_mode(0o500)).unwrap();

        if !rustix::process::geteuid().is_root() {
            refused("ermission");
        }

        fs::set_permissions(&research, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(lab.names().is_empty());
    }

    #[test]
    fn an_exact_name_finds_both_copies_beyond_the_browse_limit() {
        let lab = Lab::new();
        let library = &lab.library;
        let mut wanted = Vec::new();

        for shelf in [Shelf::Project, Shelf::Personal] {
            let text = definition(shelf.folder());
            let path = library.destination(shelf, "same").unwrap();
            assert!(matches!(
                library.export(shelf, "same", &text),
                Ok(Export::Saved)
            ));

            for i in 0..LISTED {
                let other = path.with_file_name(format!("earlier-{i}.toml"));
                fs::write(other, &text).unwrap();
            }

            wanted.push((shelf, path));
        }

        let (entries, skipped) = library.entries();
        assert_eq!((entries.len(), skipped), (LISTED * 2, 0));
        assert!(entries.iter().all(|entry| entry.name != "same"));
        assert_eq!(library.named("same"), wanted);
    }

    #[test]
    fn listing_finds_questions_beside_other_definitions() {
        let lab = Lab::new();
        let library = &lab.library;
        assert!(library.entries().0.is_empty());
        assert!(!lab.root.path().join("home").exists());

        for name in ["second", "first"] {
            library
                .export(Shelf::Project, name, &definition(name))
                .unwrap();
        }

        library
            .export(Shelf::Personal, "mine", &definition("mine"))
            .unwrap();
        let research = lab.root.path().join("project/research");
        fs::write(research.join("campaign.toml"), "version = 1\nclaim = 'x'").unwrap();
        fs::write(research.join("notes.md"), "ignored").unwrap();
        fs::create_dir(research.join("nested")).unwrap();
        fs::write(research.join("nested/deep.toml"), definition("deep")).unwrap();
        let (entries, others) = library.entries();

        for entry in &entries {
            assert_eq!(entry.brief.question(), entry.name);
            assert_eq!(
                entry.path,
                library.destination(entry.shelf, &entry.name).unwrap()
            );
        }

        let names: Vec<_> = entries.iter().map(|e| (&*e.name, e.shelf)).collect();
        assert_eq!(
            names,
            [
                ("first", Shelf::Project),
                ("second", Shelf::Project),
                ("mine", Shelf::Personal)
            ]
        );
        assert_eq!(others, 1);
    }
}
