//! The rich welcome fills the visible pane in the normal terminal buffer.
//! Reserve the bottom rows for the question before history arrives.
//! Neither graphics nor wrapping participates in line input.

mod blocks;
mod display;
mod images;

use unicode_width::UnicodeWidthChar;

use super::escape::displayed;
use display::Color;
pub(super) use display::Display;
use images::Images;

const TITLE: &str = "Shallow Thought";
const MINISTRY: &str = "Ministry of Extremely Serious Science";
const MESS: &str = "MESS";
const RESET: &str = "\x1b[0m";
const IDLE: Portrait = Portrait {
    id: "idle",
    png: include_bytes!("../../../assets/brand/exports/idle.png"),
};

#[derive(Clone, Copy)]
struct Portrait {
    id: &'static str,
    png: &'static [u8],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Art {
    Full,
    Compact,
    None,
}

impl Art {
    fn cols(self) -> usize {
        match self {
            Self::Full => 22,
            Self::Compact => 15,
            Self::None => 0,
        }
    }

    fn gutter(self) -> &'static str {
        if self == Self::None { "" } else { "  " }
    }

    fn rows(self) -> usize {
        match self {
            Self::Full => 8,
            Self::Compact => 6,
            Self::None => 0,
        }
    }
}

pub(super) struct Welcome {
    pub(super) header: String,
    images: Option<Images>,
    question: String,
    list_rows: usize,
    display: Option<Display>,
}

impl Welcome {
    pub(super) fn new(
        display: Option<Display>,
        label: Option<&str>,
        greeting: &str,
        hints: &str,
    ) -> Self {
        display
            .and_then(|screen| Self::fit(screen, label, greeting, hints, IDLE))
            .unwrap_or_else(|| Self {
                header: plain(label),
                ..Self::lists(greeting, hints)
            })
    }

    pub(super) fn lists(greeting: &str, hints: &str) -> Self {
        Self {
            header: String::new(),
            images: None,
            question: format!("{greeting}\n\n{hints}\n"),
            list_rows: 0,
            display: None,
        }
    }

    pub(super) fn draw<E>(&self, send: impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        if let Some(images) = &self.images {
            images.draw(send)?;
        }

        Ok(())
    }

    pub(super) fn prompt(&self, mut recent: Vec<String>) -> String {
        let Some(display) = self.display else {
            recent.push(self.question.clone());
            return recent.join("\n\n");
        };

        let mut body = String::new();
        let mut gap = self.list_rows;

        for section in recent {
            let lines = wrap(&escaped(&section), display.width());
            gap = gap.saturating_sub(lines.len() + 1);
            body.push_str(&lines.join("\n"));
            body.push_str("\n\n");
        }

        // Move down only. Long histories can scroll naturally without
        // positioning the question on top of a warning or a draft ID.
        if gap > 0 {
            body.push_str(&format!("\x1b[{gap}B"));
        }

        body.push_str(&self.question);
        body
    }

    pub(super) fn lines(&self, text: String) -> String {
        match self.display {
            Some(screen) => screen.lines(text),
            None => text,
        }
    }

    pub(super) fn needs_newline(&self) -> bool {
        self.display.is_some_and(|screen| !screen.echoes_enter)
    }

    pub(super) fn reset_style<E>(&self, send: impl FnOnce(&str) -> Result<(), E>) {
        if self.display.is_some() {
            let _ = send("\x18\x1b[0m");
        }
    }

    pub(super) fn retire<E>(&self, send: impl FnMut(&str) -> Result<(), E>) -> Result<(), E> {
        if let Some(images) = &self.images {
            images.retire(send)?;
        }

        Ok(())
    }

    fn fit(
        screen: Display,
        label: Option<&str>,
        greeting: &str,
        hints: &str,
        portrait: Portrait,
    ) -> Option<Self> {
        let width = screen.width();

        if width < TITLE.len() + 2 + MESS.len() {
            return None;
        }

        let greeting = wrap(greeting, width);
        let instructions = wrap(hints, width);
        // One row separates the input, another belongs to the actual caret.
        let available =
            usize::from(screen.size.ws_row).checked_sub(greeting.len() + instructions.len() + 2)?;

        let accent = match screen.color {
            Color::Rgb => "\x1b[1;38;2;249;108;19m",
            Color::Indexed => "\x1b[1;38;5;208m",
            Color::Mono => "\x1b[1m",
        };

        let layout = [Art::Full, Art::Compact, Art::None]
            .into_iter()
            .find_map(|art| Header::fit(art, screen, available, label))?;
        let spare = available - layout.rows;
        let (header, images) = layout.render(screen, portrait, accent);
        let mut question = String::new();

        if spare > 1 {
            question.push('\n');
        }

        for line in greeting {
            question.push_str(&format!("\x1b[1m{line}{RESET}\n"));
        }

        if spare > 0 {
            question.push('\n');
        }

        question.push_str(&instructions.join("\n"));
        question.push('\n');

        if screen.blocks {
            question.push_str(&format!(
                "{accent}────{RESET}\x1b[2m{}",
                "─".repeat(width - 4)
            ));
        }

        question.push_str(RESET);
        Some(Self {
            header: screen.lines(header),
            images,
            question,
            // The first two spare rows separate the greeting from its neighbours.
            list_rows: spare.saturating_sub(2),
            display: Some(screen),
        })
    }
}

struct Header {
    art: Art,
    rows: usize,
    title: usize,
    copy: Vec<String>,
}

impl Header {
    fn fit(art: Art, screen: Display, available: usize, label: Option<&str>) -> Option<Self> {
        if art != Art::None && !screen.blocks {
            return None;
        }

        let room = screen
            .width()
            .checked_sub(art.cols() + art.gutter().len())?;

        if room < TITLE.len() + 2 + MESS.len() || (art == Art::Full && room < MINISTRY.len()) {
            return None;
        }

        let mut copy = wrap(MINISTRY, room);
        let context = label.map(|s| wrap(&escaped(s), room)).unwrap_or_default();

        if art == Art::Full && copy.len() + context.len() + 2 < art.rows() {
            copy.push(String::new());
        }

        copy.extend(context);
        let needed = 1 + copy.len();
        let rows = art.rows().max(needed);

        if rows > available || (art != Art::None && rows != art.rows()) {
            return None;
        }

        Some(Self {
            art,
            rows,
            title: (rows - needed).div_ceil(2),
            copy,
        })
    }

    fn render(
        mut self,
        screen: Display,
        portrait: Portrait,
        accent: &str,
    ) -> (String, Option<Images>) {
        let mut images = if self.art == Art::Full {
            Images::prepare(screen, portrait.png)
        } else {
            None
        };

        let blocks = if images.is_none() {
            blocks::render(self.art, portrait.id, screen.color)
        } else {
            None
        };

        let gutter = self.art.gutter();
        let blank = " ".repeat(self.art.cols());
        let indent = self.art.cols() + gutter.len();
        let mut title = format!("{accent}{TITLE}{RESET}");

        // In a full header the Ministry occupies the second line. Use the
        // third for the label only when the workspace has left it free.
        if let Some(images) = &mut images
            && let Some(line) = self.copy.get_mut(1).filter(|s| s.is_empty())
            && let Some(col) = images.add_seal(screen, self.title, indent + MINISTRY.len() + 2)
        {
            *line = format!("{}{MESS}", " ".repeat(col - indent));
        } else {
            let gap = screen.width() - indent - TITLE.len() - MESS.len();
            title.push_str(&" ".repeat(gap));
            title.push_str(MESS);
        }

        self.copy.insert(0, title);
        // Clear only the visible page on arrival and explicit refresh.
        // Leave saved scrollback and the terminal's input modes alone.
        let mut header = format!("{RESET}\x1b[2J\x1b[H");

        for row in 0..self.rows {
            let left = blocks.as_ref().map_or(&blank, |grid| &grid[row]);
            let text = row.checked_sub(self.title).and_then(|i| self.copy.get(i));
            header.push_str(left);
            header.push_str(gutter);
            header.push_str(text.map_or("", String::as_str));
            header.push_str(RESET);
            header.push('\n');
        }

        (header, images)
    }
}

fn escaped(text: &str) -> String {
    displayed(text).replace('\t', "\\t")
}

pub(super) fn plain(label: Option<&str>) -> String {
    let mut header = format!("{TITLE}\n{MINISTRY}");

    if let Some(label) = label {
        header.push_str(&format!("\n{label}"));
    }

    header.push_str("\n\n");
    header
}

// Measure after escaping. Prefer a space, but keep every character of a
// long identifier or path even on a split terminal.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();

    for mut line in text.split('\n') {
        while let Some((prefix, remainder)) = split(line, width) {
            lines.push(prefix.to_owned());
            line = remainder;
        }

        lines.push(line.to_owned());
    }

    lines
}

fn split(line: &str, width: usize) -> Option<(&str, &str)> {
    let mut space = None;
    let mut cells = 0;

    for (index, ch) in line.char_indices() {
        if ch == ' ' {
            space = Some(index);
        }

        cells += ch.width().unwrap_or(0);

        if cells > width {
            let end = space.unwrap_or(index);
            return Some((&line[..end], &line[end + usize::from(space.is_some())..]));
        }
    }

    None
}

#[cfg(test)]
mod tests;
