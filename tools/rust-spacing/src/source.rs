//! Line geometry of the original text and the copy handed to the parser.
//!
//! Every position is a byte offset into the original text or a 1-based line
//! number counted by `\n`, as the parser counts them. Visual columns are never
//! used, so tabs, wide characters and combining marks cannot shift a fix.

const BOM: &str = "\u{feff}";

/// The original text with the byte offset of every line start.
#[derive(Debug)]
pub(crate) struct Source<'a> {
    pub(crate) text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Source<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));

        // A final newline ends the last line rather than starting an empty one.
        if starts.len() > 1 && starts.last() == Some(&text.len()) {
            starts.pop();
        }

        Source { text, starts }
    }

    pub(crate) fn start(&self, line: usize) -> usize {
        self.starts[line - 1]
    }

    /// The line with its terminator, if any.
    pub(crate) fn full(&self, line: usize) -> &'a str {
        let end = self.starts.get(line).copied().unwrap_or(self.text.len());
        &self.text[self.start(line)..end]
    }

    pub(crate) fn terminator(&self, line: usize) -> &'a str {
        let full = self.full(line);

        if full.ends_with("\r\n") {
            &full[full.len() - 2..]
        } else if full.ends_with('\n') {
            &full[full.len() - 1..]
        } else {
            ""
        }
    }

    /// The line without its terminator.
    pub(crate) fn content(&self, line: usize) -> &'a str {
        let full = self.full(line);
        &full[..full.len() - self.terminator(line).len()]
    }

    pub(crate) fn is_blank(&self, line: usize) -> bool {
        self.content(line).chars().all(is_whitespace)
    }

    pub(crate) fn indentation(&self, line: usize) -> &'a str {
        let content = self.content(line);
        &content[..content.len() - content.trim_start_matches(is_whitespace).len()]
    }

    /// The 1-based line containing `byte`, or the last line at the end of text.
    pub(crate) fn line_of(&self, byte: usize) -> usize {
        self.starts.partition_point(|&start| start <= byte)
    }
}

/// Rust's `Pattern_White_Space`, which the lexer skips between tokens.
pub(crate) fn is_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{85}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Replaces a byte order mark and a shebang line with spaces of the same byte
/// length. The parser would otherwise strip them and shift every offset.
pub(crate) fn parse_copy(text: &str) -> String {
    let mut copy = text.to_owned();
    let mut at = 0;

    if copy.starts_with(BOM) {
        copy.replace_range(..BOM.len(), &" ".repeat(BOM.len()));
        at = BOM.len();
    }

    // A shebang is `#!` not followed by `[`, which would start an inner
    // attribute. It runs to the end of the first line.
    let rest = &copy[at..];

    if rest.starts_with("#!") && !rest[2..].trim_start_matches(is_whitespace).starts_with('[') {
        let end = rest.find('\n').map_or(copy.len(), |line| at + line);
        let width = end - at;
        copy.replace_range(at..end, &" ".repeat(width));
    }

    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_follow_the_parser_and_keep_terminators() {
        let source = Source::new("a\r\n\n  b");
        assert_eq!(source.full(3), "  b");
        assert_eq!(source.terminator(1), "\r\n");
        assert_eq!(source.content(1), "a");
        assert!(source.is_blank(2));
        assert_eq!(source.indentation(3), "  ");
        assert_eq!(source.terminator(3), "");
        assert_eq!(source.line_of(0), 1);
        assert_eq!(source.line_of(3), 2);
        assert_eq!(source.line_of(5), 3);
        assert_eq!(Source::new("a\n").line_of(2), 1);
    }

    #[test]
    fn masking_keeps_byte_offsets() {
        let text = "\u{feff}#!/usr/bin/env run\nfn main() {}\n";
        let copy = parse_copy(text);
        assert_eq!(copy.len(), text.len());
        assert!(copy[..copy.find('\n').unwrap()].trim().is_empty());
        assert_eq!(
            parse_copy("#![allow(dead_code)]\n"),
            "#![allow(dead_code)]\n"
        );
    }
}
