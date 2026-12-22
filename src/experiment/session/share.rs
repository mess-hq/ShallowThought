//! Give a question a reusable name, or start again from one.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::super::plan::valid_name;
use super::library::{Export, Shelf};
use super::{
    Brief, CARET, EARLY, Origin, Runs, Session, Source, Step, diagnostic, displayed, invalid,
    problem,
};

const PRIVATE: &str = "No copy was made. Your private draft is unchanged.";

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// Offers one reusable copy. Any answer but a confirmed name keeps the
    /// question private.
    pub(super) fn finish(&mut self, brief: &Brief) -> Step<()> {
        let mut notice = String::new();

        loop {
            let key = self.ask(
                &format!("{notice}\nSave a reusable copy as well?\n[Enter] Keep private   [P] Project   [M] Personal\n"),
                CARET,
            )?;

            let shelf = match key.trim().to_ascii_lowercase().as_str() {
                "" => return Ok(()),
                "p" => Shelf::Project,
                "m" => Shelf::Personal,
                _ => {
                    notice = "Type P, M or Enter.\n".into();
                    continue;
                }
            };

            match self.copy(brief, shelf)? {
                Ok(saved) => return self.show(&saved),
                Err(reason) => notice = format!("{reason}\n"),
            }
        }
    }

    // The inner error explains why there is no copy.
    fn copy(&mut self, brief: &Brief, shelf: Shelf) -> Step<Result<String, String>> {
        let definition = match brief.definition() {
            Ok(definition) => definition,
            Err(error) => return Ok(Err(problem(PRIVATE, &error))),
        };

        let mut prompt = format!(
            "Name the {} copy, for example linux-summary. Enter alone goes back.",
            shelf.label()
        );

        loop {
            let line = self.ask(&prompt, "Name › ")?;
            let name = line.trim();

            if name.is_empty() {
                return Ok(Err(PRIVATE.into()));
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
                return Ok(Err(PRIVATE.into()));
            }

            match self.library.export(shelf, name, &definition) {
                Ok(Export::Saved) => {
                    return Ok(Ok(format!(
                        "\nSaved {shown}\nOpen it again with /open {name} in tho.\n\n"
                    )));
                }
                Ok(Export::Taken) => prompt = taken,
                Err(error) => return Ok(Err(problem(PRIVATE, &error))),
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
                self.project_previews += 1;
                let code = format!("{:03}{}", (self.code_draw)() % 1000, self.project_previews);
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

    /// Reads a reusable question and notes which file it was. `None` leaves
    /// a notice for the front prompt unless the person simply went back.
    pub(super) fn reopen(&mut self, argument: &str) -> Step<Option<(Brief, Origin)>> {
        let Some(path) = self.choose(argument)? else {
            return Ok(None);
        };

        match Brief::read(&path) {
            Ok((brief, sha256)) => Ok(Some((
                brief,
                Origin::File {
                    path: path.to_str().map(str::to_owned),
                    sha256,
                },
            ))),
            Err(error) => {
                self.report("Cannot open", &error);
                Ok(None)
            }
        }
    }

    fn choose(&mut self, argument: &str) -> Step<Option<PathBuf>> {
        let mut argument = argument.to_owned();
        let mut heading = "Saved questions";

        loop {
            if argument.is_empty() {
                let (entries, others) = self.library.entries();

                if entries.is_empty() {
                    self.notice = Some(
                        "No saved questions in research/ here or in your private home. Use /open FILE for one kept elsewhere."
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

            let mut found = self.library.named(&argument);

            if found.len() < 2 {
                if found.is_empty() {
                    self.report(
                        "Cannot open",
                        &invalid(format!(
                            "no saved question is named {argument}. Use ./{argument} for a file"
                        )),
                    );
                }

                return Ok(found.pop());
            }

            heading = "That name is in both places. Saved questions";
            argument.clear();
        }
    }
}
