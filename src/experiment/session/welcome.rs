//! The opening question in ordinary scrollback. The session still owns
//! flushing, discarding early replies and printing the unstyled caret.

use std::{env, io};

use rustix::termios::{Winsize, tcgetwinsize};
use unicode_width::UnicodeWidthStr;

use super::entry::{INSTRUCTIONS, Place};

const TITLE: &str = "Shallow Thought";
const MINISTRY: &str = "Ministry of Extremely Serious Science";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Welcome {
    Plain,
    Rich { columns: usize, color: bool },
}

impl Welcome {
    // Called only at natural boundaries of an interactive question. Sizing
    // stdout needs no cursor report and consumes no bytes from stdin.
    pub fn terminal() -> Self {
        Self::select(
            env::var("TERM").ok().as_deref(),
            env::var("THO_UI").ok().as_deref(),
            env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()),
            tcgetwinsize(io::stdout()).ok(),
        )
    }

    fn select(term: Option<&str>, ui: Option<&str>, no_color: bool, size: Option<Winsize>) -> Self {
        let Some(size) = size else {
            return Self::Plain;
        };

        // Allow for the longest instruction, a separate project line,
        // the five-line greeting and a spare column to avoid auto-wrap.
        if ui == Some("plain") || size.ws_col < 78 || size.ws_row < 16 {
            return Self::Plain;
        }

        let indexed = match term {
            Some(
                "xterm-256color"
                | "screen-256color"
                | "tmux-256color"
                | "rxvt-unicode-256color"
                | "xterm-kitty"
                | "alacritty"
                | "wezterm"
                | "xterm-ghostty"
                | "foot",
            ) => true,
            Some("xterm" | "xterm-color" | "screen" | "tmux" | "rxvt-unicode" | "linux") => false,
            _ => return Self::Plain,
        };

        Self::Rich {
            columns: usize::from(size.ws_col),
            color: indexed && !no_color,
        }
    }

    pub fn masthead(self, place: &Place) -> String {
        let (indent, accent, reset) = match self {
            Self::Plain => ("", "", ""),
            Self::Rich { color: true, .. } => ("  ", "\x1b[1;38;5;208m", "\x1b[0m"),
            Self::Rich { color: false, .. } => ("  ", "", ""),
        };

        let mut text = format!("{indent}{accent}{TITLE}{reset}\n{indent}{MINISTRY}");

        if let Some(label) = place.label() {
            text.push('\n');
            text.push_str(&self.workspace(indent, &label, place.project_name()));
        }

        text.push_str("\n\n");
        text
    }

    fn workspace(self, indent: &str, label: &str, project: Option<&str>) -> String {
        let Some(project) = project else {
            return format!("{indent}{label}");
        };
        let line = format!("{indent}{label} · project {project}");

        // The directory is already escaped and byte-limited. Keep the whole
        // validated project name even when it needs a line of its own.
        if let Self::Rich { columns, .. } = self
            && line.width_cjk() >= columns
        {
            return format!("{indent}{label}\n{indent}project {project}");
        }

        line
    }

    pub fn question(self, greeting: &str) -> String {
        let Self::Rich { color, .. } = self else {
            return greeting.to_owned();
        };

        greeting
            .lines()
            .map(|line| match (line.is_empty(), color) {
                (true, _) => String::new(),
                (false, true) => format!("  \x1b[1m{line}\x1b[0m"),
                (false, false) => format!("  {line}"),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn prompt(self, greeting: &str) -> String {
        let question = self.question(greeting);
        match self {
            Self::Plain => format!(
                "{question}\n\n{INSTRUCTIONS}\nType /open for a saved question or q then Enter to quit.\n"
            ),
            Self::Rich { columns, .. } => {
                // Box drawing characters can occupy two cells in CJK locales.
                let rule = "─".repeat(columns.min(80).saturating_sub(3) / "─".width_cjk());
                format!(
                    "{question}\n\n  {INSTRUCTIONS}\n\n  /open  Saved questions     /help  Commands     q  Quit\n  {rule}"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::session::{CARET, greeting};

    #[test]
    fn a_complete_welcome_fits_even_with_a_long_project_and_the_rare_greeting() {
        let root = tempfile::tempdir().unwrap();
        let project = "a".repeat(64);
        std::fs::write(
            root.path().join("tho.toml"),
            format!("version=1\nname='{project}'\nsource='.'\n[campaigns]\n[evaluators]\n"),
        )
        .unwrap();
        let name = format!("界e\u{301}\t\u{1b}[2J{}", "界".repeat(50));
        let path = root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        let place = Place::at(Some(path));
        let view = Welcome::Rich {
            columns: 78,
            color: false,
        };
        let head = view.masthead(&place);
        assert!(head.contains(r"界e\u{301}\t\u{1b}[2J"), "{head}");
        assert!(head.ends_with(&format!("…\n  project {project}\n\n")));
        assert!(
            Welcome::Plain
                .masthead(&place)
                .ends_with(&format!("… · project {project}\n\n"))
        );

        for draw in std::iter::once(0).chain((0..16).map(|n| n * 100 + 1)) {
            let prompt = view.prompt(greeting::choose(draw, None));
            let screen = format!("{head}{prompt}\n{CARET}");
            assert!(!screen.contains(['\t', '\x1b']));
            assert!(screen.lines().count() <= 16, "{screen}");
            assert!(screen.lines().all(|line| line.width_cjk() < 78), "{screen}");
        }
    }

    #[test]
    fn a_wide_name_can_fit_despite_its_utf8_byte_count() {
        let view = Welcome::Rich {
            columns: 80,
            color: false,
        };
        let label = format!("Working in {}", "界".repeat(16));
        let project = "a".repeat(20);
        let line = view.workspace("  ", &label, Some(&project));
        assert!(line.len() > 80 && line.width_cjk() < 80 && !line.contains('\n'));
        assert!(
            view.workspace("  ", &label, Some(&"b".repeat(30)))
                .contains('\n')
        );
    }

    #[test]
    fn unknown_dimensions_and_insufficient_space_always_fall_back() {
        let choose = |size| Welcome::select(Some("xterm-256color"), Some("rich"), false, size);
        assert_eq!(choose(None), Welcome::Plain);

        for (ws_col, ws_row) in [(0, 0), (77, 24), (80, 15), (48, 12)] {
            let size = Winsize {
                ws_col,
                ws_row,
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            assert_eq!(choose(Some(size)), Welcome::Plain);
        }
    }
}
