//! Show saved or untrusted text without letting a terminal act on it.
//! Evidence keeps its raw bytes. Only what a person reads is escaped.

// Quotes and backslashes have an escape but no effect on a terminal.
pub(super) fn printable(ch: char) -> bool {
    matches!(ch, '"' | '\'' | '\\') || ch.escape_debug().count() == 1
}

// Reports are compared byte for byte, so older formats must keep their raw
// diagnostics. Keep the line breaks and tabs of any text shown whole.
pub(crate) fn displayed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for ch in text.chars() {
        if matches!(ch, '\n' | '\t') || printable(ch) {
            out.push(ch);
        } else {
            out.extend(ch.escape_debug());
        }
    }

    out
}

// Nothing encloses a diagnostic, so quotes stay readable. It can quote any
// part of a damaged file, and must not add a line of its own.
pub(super) fn diagnostic(text: &str, budget: usize) -> String {
    shorten(text, budget, printable).0
}

pub(super) fn excerpt(text: &str, budget: usize) -> String {
    preview(text, budget).0
}

// Report truncation separately since a claim can itself end with an ellipsis.
pub(super) fn preview(text: &str, budget: usize) -> (String, bool) {
    shorten(text, budget, |ch| ch == '\'')
}

// Escape one character at a time so the end cannot fall inside a control
// escape or a UTF-8 sequence.
fn shorten(text: &str, budget: usize, literal: impl Fn(char) -> bool) -> (String, bool) {
    let mut out = String::new();

    for ch in text.chars() {
        let start = out.len();

        if literal(ch) {
            out.push(ch);
        } else {
            out.extend(ch.escape_debug());
        }

        if out.len() > budget {
            out.truncate(start);
            out.push('…');
            return (out, true);
        }
    }

    (out, false)
}

#[cfg(test)]
mod tests {
    use super::{diagnostic, displayed, preview};

    #[test]
    fn boundaries_preserve_utf8_and_whole_escapes() {
        assert_eq!(preview("é界", 4), ("é…".into(), true));
        assert_eq!(preview("é界", 5), ("é界".into(), false));
        assert_eq!(preview("x\u{1b}y", 6), ("x…".into(), true));
        assert_eq!(preview("x\u{1b}y", 7), ("x\\u{1b}…".into(), true));
        assert_eq!(preview("\"…", 5), ("\\\"…".into(), false));
    }

    #[test]
    fn a_diagnostic_stays_on_one_line_and_other_text_keeps_its_lines() {
        let text = "field \"a\\b\"\n\u{1b}[2J";
        assert_eq!(diagnostic(text, 64), r#"field "a\b"\n\u{1b}[2J"#);
        assert_eq!(diagnostic(text, 8), "field \"a…");
        assert_eq!(displayed(text), "field \"a\\b\"\n\\u{1b}[2J");
        assert_eq!(displayed(&displayed(text)), displayed(text));
    }
}
