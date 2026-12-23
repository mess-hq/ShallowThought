//! Give a question a reusable name, or start again from one.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::super::plan::valid_name;
use super::library::{Export, Shelf};
use super::{
    Brief, CARET, Draft, EARLY, Leave, Origin, Runs, Session, Source, Step, diagnostic, displayed,
    invalid, problem,
};
use crate::experiment::{
    Error,
    definition::agents::{Selection, Stored},
};

const PRIVATE: &str = "No copy was made. Your private draft is unchanged.";

pub(super) struct Imported {
    pub brief: Brief,
    pub origin: Origin,
    pub selected: Option<Selection>,
}

enum CopyOutcome {
    Saved(String),
    Retry(String),
    Reload(String),
}

fn refused(error: &Error) -> CopyOutcome {
    CopyOutcome::Retry(problem(PRIVATE.trim_end_matches('.'), error))
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// Offers one reusable copy. Return a reason to reload if the draft
    /// can no longer be confirmed as the version on screen.
    pub(super) fn finish(&mut self, draft: &Draft) -> Step<Option<String>> {
        if let Some(reason) = self.reload_reason(draft) {
            return Ok(Some(reason));
        }

        let mut notice = String::new();

        loop {
            let key = self.ask(
                &format!("{notice}\nSave a reusable copy as well?\n[Enter] Keep private   [P] Project   [M] Personal\n"),
                CARET,
            )?;

            let shelf = match key.trim().to_ascii_lowercase().as_str() {
                "" => return Ok(None),
                "p" => {
                    if self.review_flag {
                        self.library.project =
                            super::Place::at(self.place.directory.clone()).root();
                    }

                    Shelf::Project
                }
                "m" => Shelf::Personal,
                _ => {
                    notice = "Type P, M or Enter.\n".into();
                    continue;
                }
            };

            match self.copy(draft, shelf)? {
                CopyOutcome::Saved(saved) => {
                    self.show(&saved)?;
                    return Ok(None);
                }
                CopyOutcome::Retry(reason) => notice = format!("{reason}\n"),
                CopyOutcome::Reload(reason) => return Ok(Some(reason)),
            }
        }
    }

    // Comparing the committed draft includes the revision, even if an
    // edit was undone. Each read ends before asking for more input.
    fn reload_reason(&self, draft: &Draft) -> Option<String> {
        match self.drafts.load(&draft.id) {
            Ok(latest) if latest == *draft => None,
            Ok(_) => Some(
                "No copy was made. This draft changed in another terminal. Load it and confirm again."
                    .into(),
            ),
            Err(error) => Some(problem("No copy was made. Cannot check this draft", &error)),
        }
    }

    fn export_settings(&self, draft: &Draft) -> Result<Stored, Error> {
        let db = self
            .drafts
            .history()?
            .ok_or_else(|| invalid("missing draft history"))?;
        let mut stored = Stored::read(&db, &draft.id)?;

        stored.selection = Selection::initial(&self.library.home, stored.selection.as_ref());

        Ok(stored)
    }

    fn copy(&mut self, draft: &Draft, shelf: Shelf) -> Step<CopyOutcome> {
        let settings = match self.export_settings(draft) {
            Ok(settings) => settings,
            Err(error) => return Ok(refused(&error)),
        };

        let definition = match draft.brief.portable(settings.selection.as_ref()) {
            Ok(definition) => definition,
            Err(error) => return Ok(refused(&error)),
        };

        let mut prompt = format!(
            "Name the {} copy, for example linux-summary. Enter alone goes back.",
            shelf.label()
        );

        loop {
            let line = self.ask(&prompt, "Name › ")?;
            let name = line.trim();

            if name.is_empty() {
                return Ok(CopyOutcome::Retry(PRIVATE.into()));
            }

            let path = match self.library.destination(shelf, name) {
                Ok(path) => path,
                Err(error) => {
                    prompt = problem("Not a usable name", &error);
                    continue;
                }
            };

            let shown = displayed(&path.display().to_string());
            let taken = format!("{shown} already exists and was left alone. Choose another name.");

            if path.symlink_metadata().is_ok() {
                prompt = taken;
                continue;
            }

            if !self.confirm(shelf, name, &shown, &definition)? {
                return Ok(CopyOutcome::Retry(PRIVATE.into()));
            }

            // Export starts by staging the previewed bytes in the destination.
            // Check again before even a temporary file can become visible.
            if let Some(reason) = self.reload_reason(draft) {
                return Ok(CopyOutcome::Reload(reason));
            }

            if self.export_settings(draft).as_ref().ok() != Some(&settings) {
                return Ok(CopyOutcome::Retry(
                    "Agent settings changed. Preview again. No copy was made.".into(),
                ));
            }

            if self.cancel.load(Ordering::Relaxed) {
                return Err(Leave::Quit);
            }

            match self.library.export(shelf, name, &definition) {
                Ok(Export::Saved) => {
                    return Ok(CopyOutcome::Saved(format!(
                        "\nSaved {shown}\nOpen it again with /open {name} in tho.\n\n"
                    )));
                }
                Ok(Export::Taken) => prompt = taken,
                Err(error) => return Ok(refused(&error)),
            }
        }
    }

    fn confirm(&mut self, shelf: Shelf, name: &str, shown: &str, definition: &str) -> Step<bool> {
        let contents = displayed(definition.trim_end()).replace('\n', "\n  ");

        let warning = match shelf {
            Shelf::Project => "Anyone who can read this project will be able to read it.",
            Shelf::Personal => "It stays in your private home.",
        };

        let preview = format!("\n{shown} will contain\n\n  {contents}\n\n{warning}");
        self.present(&preview, EARLY)?;

        // Issue the code after dropping early replies. The counter keeps a
        // previous code invalid even if two draws in this session coincide.
        let file = format!("{}/{name}.toml", shelf.folder());

        let code = match shelf {
            Shelf::Project => {
                let code = self.fresh_code();
                self.show(&format!(
                    "Save {file} in this project?\nType {code} to confirm, or press Enter to cancel.\n{CARET}"
                ))?;
                Some(code)
            }
            Shelf::Personal => {
                self.show(&format!("Save {file} in your private home? [y/N]\n{CARET}"))?;
                None
            }
        };

        // A refused line ends this attempt too. A retry needs a full preview.
        match self.line()? {
            Ok(answer) => Ok(match code {
                Some(code) => answer.trim() == code,
                None => matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
            }),
            Err(reason) => {
                self.show(&format!("{reason}\n"))?;
                Ok(false)
            }
        }
    }

    pub(super) fn fresh_code(&mut self) -> String {
        self.project_previews += 1;
        format!("{:03}{}", (self.code_draw)() % 1000, self.project_previews)
    }

    /// Reads a reusable question and notes which file it was. `None` leaves
    /// a notice for the front prompt unless the person simply went back.
    pub(super) fn reopen(&mut self, argument: &str) -> Step<Option<Imported>> {
        let Some(path) = self.choose(argument)? else {
            return Ok(None);
        };

        match Brief::open(&path) {
            Ok((brief, sha256, selected)) => Ok(Some(Imported {
                brief,
                selected,
                origin: Origin::File {
                    path: path.to_str().map(str::to_owned),
                    sha256,
                },
            })),
            Err(error) => {
                self.report("Cannot open", &error);
                Ok(None)
            }
        }
    }

    fn choose(&mut self, argument: &str) -> Step<Option<PathBuf>> {
        let mut argument = argument.to_owned();
        let mut heading = "Saved questions";

        while argument.is_empty() {
            let (entries, others) = self.library.entries();

            if entries.is_empty() {
                self.notice = Some(
                    "No saved questions in research/ here or in your private home. \
                     Use /open FILE for one kept elsewhere."
                        .into(),
                );
                return Ok(None);
            }

            let mut lines = vec![format!("\n{heading}")];
            lines.extend(entries.iter().enumerate().map(|(n, entry)| {
                format!(
                    "{:3}  {}  ({})  {}",
                    n + 1,
                    entry.name,
                    entry.shelf.label(),
                    diagnostic(entry.brief.question(), 48)
                )
            }));

            if others > 0 {
                lines.push(format!(
                    "     {others} other TOML files there are not readable as questions"
                ));
            }

            lines.push("Type a number, a name or a file path. Enter alone goes back.".into());
            let line = self.ask(&lines.join("\n"), CARET)?;
            let answer = line.trim();

            if answer.is_empty() {
                return Ok(None);
            }

            if let Ok(number) = answer.parse::<usize>() {
                if let Some(entry) = number.checked_sub(1).and_then(|n| entries.get(n)) {
                    return Ok(Some(entry.path.clone()));
                }

                heading = "There is no such number. Saved questions";
                continue;
            }

            argument = answer.to_owned();
        }

        // A bare name means a saved question. Use ./NAME for a file.
        if !valid_name(&argument) {
            let directory = self.place.directory.as_deref().unwrap_or(Path::new("."));
            return Ok(Some(directory.join(&argument)));
        }

        self.choose_named(&argument)
    }

    // Either match can be beyond the browsing limit. Keep both paths until
    // the user chooses, even if one cannot be read as a question.
    fn choose_named(&mut self, name: &str) -> Step<Option<PathBuf>> {
        let found = self.library.named(name);

        match found.as_slice() {
            [] => {
                self.report(
                    "Cannot open",
                    &invalid(format!(
                        "no saved question is named {name}. Use ./{name} for a file"
                    )),
                );
                return Ok(None);
            }
            [(_, path)] => return Ok(Some(path.clone())),
            _ => {}
        }

        let mut lines = vec!["That name is in both places.".to_owned()];

        for (n, (shelf, path)) in found.iter().enumerate() {
            let summary = Brief::read(path)
                .map(|(brief, _)| diagnostic(brief.question(), 48))
                .unwrap_or_else(|_| "Unreadable question".into());
            lines.push(format!(
                "{:3}  {name}  ({})  {summary}",
                n + 1,
                shelf.label()
            ));
        }

        lines.push("Type a number. Enter alone goes back.".into());
        let choices = lines.join("\n");
        let mut notice = "";

        loop {
            let line = self.ask(&format!("{notice}{choices}"), CARET)?;
            let answer = line.trim();

            if answer.is_empty() {
                return Ok(None);
            }

            if let Ok(number) = answer.parse::<usize>()
                && let Some((_, path)) = number.checked_sub(1).and_then(|n| found.get(n))
            {
                return Ok(Some(path.clone()));
            }

            notice = "There is no such number. ";
        }
    }
}
