//! Classifies the whitespace and comments between two sibling nodes.
//!
//! Siblings are adjacent in the syntax tree, so the bytes between them hold
//! only whitespace and comments. Literal contents and macro bodies belong to
//! tokens and never reach this module.

use crate::source::{Source, is_whitespace};
use crate::{Error, SkipReason};

/// A position as the parser reports it: a 1-based line and a byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pos {
    pub(crate) line: usize,
    pub(crate) byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gap {
    Separated,
    /// No blank line. One belongs above `line`.
    Missing {
        line: usize,
    },
    Skip(SkipReason),
}

/// A comment's first and last line.
#[derive(Debug)]
struct Comment {
    first: usize,
    last: usize,
}

/// Decides whether a blank line separates the node ending at `end` from the
/// node starting at `start`, and where one would go.
///
/// A comment on the earlier node's last line stays with it. Line comments
/// directly above the later node, at its indentation, lead it, so the blank
/// line goes above them. Block comments and other indentation are left to
/// review.
pub(crate) fn classify(source: &Source, end: Pos, start: Pos) -> Result<Gap, Error> {
    if end.line == start.line {
        return Ok(Gap::Skip(SkipReason::SameLine));
    }

    let blocks = block_comments(source, end.byte, start.byte)?;
    let before = &source.text[source.start(start.line)..start.byte];

    if !before.chars().all(is_whitespace) {
        return Ok(Gap::Skip(SkipReason::SameLine));
    }

    let inside = |line: usize| blocks.iter().any(|c| c.first <= line && line <= c.last);
    let middle = end.line + 1..start.line;

    if middle
        .clone()
        .any(|line| source.is_blank(line) && !inside(line))
    {
        return Ok(Gap::Separated);
    }

    if middle.is_empty() {
        return Ok(Gap::Missing { line: start.line });
    }

    let indentation = source.indentation(start.line);

    let leading = middle.clone().all(|line| {
        let content = source.content(line);

        !inside(line)
            && source.indentation(line) == indentation
            && content[indentation.len()..].starts_with("//")
    });

    if leading {
        Ok(Gap::Missing { line: middle.start })
    } else {
        Ok(Gap::Skip(SkipReason::AmbiguousComment))
    }
}

/// Lexes the trivia between `from` and `to` and returns its block comments.
fn block_comments(source: &Source, from: usize, to: usize) -> Result<Vec<Comment>, Error> {
    let gap = &source.text[from..to];
    let mut blocks = Vec::new();
    let mut at = 0;

    while let Some(c) = gap[at..].chars().next() {
        let rest = &gap[at..];

        let len = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            let len = block_len(rest).ok_or_else(|| Error::Invariant {
                line: source.line_of(from + at),
                detail: "unterminated block comment between sibling nodes".into(),
            })?;

            blocks.push(Comment {
                first: source.line_of(from + at),
                last: source.line_of(from + at + len - 1),
            });

            len
        } else if is_whitespace(c) {
            c.len_utf8()
        } else {
            return Err(Error::Invariant {
                line: source.line_of(from + at),
                detail: format!("unexpected {c:?} between sibling nodes"),
            });
        };

        at += len;
    }

    Ok(blocks)
}

/// The byte length of a possibly nested block comment at the start of `text`.
fn block_len(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = 0;

    while at < text.len() {
        let rest = &text.as_bytes()[at..];

        if rest.starts_with(b"/*") {
            depth += 1;
            at += 2;
        } else if rest.starts_with(b"*/") {
            depth -= 1;
            at += 2;

            if depth == 0 {
                return Some(at);
            }
        } else {
            at += 1;
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gap(text: &str, end: (usize, usize), start: (usize, usize)) -> Gap {
        let source = Source::new(text);
        let end = Pos {
            line: end.0,
            byte: end.1,
        };
        let start = Pos {
            line: start.0,
            byte: start.1,
        };
        classify(&source, end, start).unwrap()
    }

    #[test]
    fn blank_lines_inside_block_comments_do_not_separate() {
        let text = "a;\n/*\n\n*/\nb;\n";
        assert_eq!(
            gap(text, (1, 2), (5, 10)),
            Gap::Skip(SkipReason::AmbiguousComment)
        );
        assert_eq!(gap("a;\n\n/* x */\nb;\n", (1, 2), (4, 12)), Gap::Separated);
    }

    #[test]
    fn nested_block_comments_end_at_depth_zero() {
        assert_eq!(block_len("/* a /* b */ c */ d"), Some(17));
        assert_eq!(block_len("/* open"), None);
    }

    #[test]
    fn tokens_between_siblings_are_an_internal_error() {
        let source = Source::new("a; x\nb;\n");
        let end = Pos { line: 1, byte: 2 };
        let start = Pos { line: 2, byte: 5 };
        assert!(matches!(
            classify(&source, end, start),
            Err(Error::Invariant { line: 1, .. })
        ));
    }
}
