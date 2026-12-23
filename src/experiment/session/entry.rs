//! What a line at the front prompt means. Only an exact form is a command, so
//! that a mistyped one is never saved as a question or the other way round.

use std::path::{Path, PathBuf};

use super::super::{definition, service};
use super::diagnostic;
use super::drafts::draft_id;

pub(super) const HINTS: &str = "\
Type a question to save a private draft. Enter a run or draft ID to return.
Type /open for a saved question or q then Enter to quit.";
pub(super) const HELP: &str = "\
Type a question and press Enter. It becomes a private draft. Nothing runs.
draft-…      return to a draft
proposal-…   review an exact proposal locally. Only ask and change can use Codex
run-…        attach to a managed run
/open        choose a reusable question, or use /open NAME or /open FILE
Enter alone  refresh the lists
q            leave from any prompt. Saved drafts stay
Start the line with a space to ask about something that looks like a command.";

/// The meaning of a line at the front prompt.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Entry<'a> {
    Refresh,
    Help,
    Run(String),
    Draft(&'a str),
    Proposal(&'a str),
    Open(&'a str),
    Question(&'a str),
    Unclear(&'static str),
}

impl<'a> Entry<'a> {
    pub fn read(line: &'a str) -> Self {
        let text = line.trim();
        let (word, rest) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(word, rest)| (word, rest.trim()));

        // A pasted ID may bring the spaces around it.
        if let Some(id) = service::run_id(Path::new(text)) {
            return Self::Run(id);
        }

        if let Some(id) = draft_id(text) {
            return Self::Draft(id);
        }

        if text.strip_prefix("proposal-").is_some_and(|id| {
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Self::Proposal(text);
        }

        if text.is_empty() {
            return Self::Refresh;
        }

        if line.starts_with(char::is_whitespace) {
            return Self::Question(text);
        }

        match word {
            "/open" => Self::Open(rest),
            "/help" if rest.is_empty() => Self::Help,
            _ if rest.is_empty()
                && (word.starts_with("run-")
                    || word.starts_with("draft-")
                    || word.starts_with("proposal-")) =>
            {
                Self::Unclear(
                    "That is not a complete ID. Copy all of it, including run-, draft- or proposal- and the 32 characters after it. Nothing was saved.",
                )
            }
            _ if word
                .strip_prefix('/')
                .is_some_and(|name| name.bytes().all(|b| b.is_ascii_alphabetic())) =>
            {
                Self::Unclear(
                    "Unknown command. Use /open or /help, or start the line with a space to ask it as a question. Nothing was saved.",
                )
            }
            _ => Self::Question(text),
        }
    }
}

/// The working directory as local context. Only planning can inventory it.
pub(super) struct Place {
    pub directory: Option<PathBuf>,
    project: Option<(String, PathBuf)>,
}

impl Place {
    pub fn opening(review: bool, question: Option<&str>) -> Self {
        let directory = std::env::current_dir().ok();

        if review
            && question
                .is_some_and(|q| matches!(Entry::read(q), Entry::Draft(_) | Entry::Proposal(_)))
        {
            // Resolve project exports only if the person asks for one.
            return Self {
                directory,
                project: None,
            };
        }

        Self::at(directory)
    }

    pub fn at(directory: Option<PathBuf>) -> Self {
        Self {
            project: directory.as_deref().and_then(definition::nearest),
            directory,
        }
    }

    // A project copy goes beside its tho.toml, or here if there is none.
    pub fn root(&self) -> Option<PathBuf> {
        self.project
            .as_ref()
            .map(|(_, root)| root.clone())
            .or_else(|| self.directory.clone())
    }

    pub fn label(&self) -> Option<String> {
        let directory = self.directory.as_ref()?;
        let name = directory.file_name().unwrap_or(directory.as_os_str());
        let mut label = format!("Working in {}", diagnostic(&name.to_string_lossy(), 48));

        if let Some((project, _)) = &self.project {
            label.push_str(&format!(" · project {project}"));
        }

        Some(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_means_a_command_only_when_it_looks_exactly_like_one() {
        let run = format!("run-{}", "0".repeat(32));
        let draft = format!("draft-{}", "a".repeat(32));

        for (line, expected) in [
            ("", Entry::Refresh),
            ("  \t", Entry::Refresh),
            ("why", Entry::Question("why")),
            (" /open is slow ", Entry::Question("/open is slow")),
            ("/usr/bin/time lies", Entry::Question("/usr/bin/time lies")),
            ("run-time errors?", Entry::Question("run-time errors?")),
            ("/open", Entry::Open("")),
            ("/open  my question.toml ", Entry::Open("my question.toml")),
            ("/help", Entry::Help),
            (&run, Entry::Run(run.clone())),
            (&*format!(" {draft} "), Entry::Draft(&draft)),
        ] {
            assert_eq!(Entry::read(line), expected, "{line:?}");
        }

        for line in ["run-", "draft-123", "run-time", "/tmp", "/opne x"] {
            assert!(matches!(Entry::read(line), Entry::Unclear(_)), "{line}");
        }
    }
}
