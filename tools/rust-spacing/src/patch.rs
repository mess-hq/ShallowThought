//! Reviewable whitespace fixes that only insert line breaks.
//!
//! Each fix inserts the previous line's own terminator (`\n` or `\r\n`) at
//! the start of a line. Every other byte is copied, so comments, literals,
//! macro bodies, Unicode and the final newline stay as written. A fix is
//! verified before any text is returned.

use std::fmt::Write as _;

use quote::ToTokens;

use crate::source::Source;
use crate::{Error, check, parse};

/// Inserts a blank line above each of `lines` and verifies the result.
///
/// `lines` must be gaps that [`check`] reports for `text`. The fixed text
/// must parse to the same tokens, and checking it again must find exactly
/// the remaining gaps.
pub fn fix(text: &str, lines: &[usize]) -> Result<String, Error> {
    let lines = normalized(lines);
    let source = Source::new(text);
    let before = check(text)?;
    let gaps = before.gaps();

    if let Some(&line) = lines.iter().find(|line| !gaps.contains(line)) {
        return Err(Error::Invariant {
            line,
            detail: "requested fix is not a reported gap".into(),
        });
    }

    let mut fixed = String::with_capacity(text.len() + 2 * lines.len());
    let mut copied = 0;
    let mut inserted = 0;

    for &line in &lines {
        let at = source.start(line);
        let terminator = source.terminator(line - 1);
        fixed.push_str(&text[copied..at]);
        fixed.push_str(terminator);
        inserted += terminator.len();
        copied = at;
    }

    fixed.push_str(&text[copied..]);
    verify(text, &fixed, inserted, gaps.len() - lines.len())?;
    Ok(fixed)
}

/// A unified diff for `path` that inserts a blank line above each of
/// `lines`, with one context line on each side. Empty when there is nothing
/// to fix.
pub fn unified_diff(path: &str, text: &str, lines: &[usize]) -> Result<String, Error> {
    let lines = normalized(lines);

    if lines.is_empty() {
        return Ok(String::new());
    }

    fix(text, &lines)?;
    let source = Source::new(text);
    let (old, new) = (
        quote_path(&format!("a/{path}")),
        quote_path(&format!("b/{path}")),
    );
    let mut out = format!("diff --git {old} {new}\n--- {old}\n+++ {new}\n");
    let mut shift = 0;

    for hunk in hunks(&lines) {
        let first = hunk[0] - 1;
        let last = hunk[hunk.len() - 1];
        let old = last - first + 1;

        let _ = writeln!(
            out,
            "@@ -{first},{old} +{},{} @@",
            first + shift,
            old + hunk.len()
        );

        for line in first..=last {
            if hunk.contains(&line) {
                out.push('+');
                out.push_str(source.terminator(line - 1));
            }

            out.push(' ');
            out.push_str(source.full(line));

            if source.terminator(line).is_empty() {
                out.push_str("\n\\ No newline at end of file\n");
            }
        }

        shift += hunk.len();
    }

    Ok(out)
}

fn normalized(lines: &[usize]) -> Vec<usize> {
    let mut lines = lines.to_vec();
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Groups insertions whose context lines touch or overlap.
fn hunks(lines: &[usize]) -> Vec<Vec<usize>> {
    let mut hunks: Vec<Vec<usize>> = Vec::new();

    for &line in lines {
        match hunks.last_mut() {
            Some(hunk) if line <= hunk[hunk.len() - 1] + 2 => hunk.push(line),
            _ => hunks.push(vec![line]),
        }
    }

    hunks
}

fn verify(text: &str, fixed: &str, inserted: usize, remaining: usize) -> Result<(), Error> {
    let fail = |detail: &str| Error::Invariant {
        line: 0,
        detail: detail.into(),
    };

    if fixed.len() != text.len() + inserted {
        return Err(fail("fix changed more than line breaks"));
    }

    let tokens = |text: &str| parse(text).map(|file| file.to_token_stream().to_string());
    let same = tokens(text)? == tokens(fixed)?;
    proc_macro2::extra::invalidate_current_thread_spans();

    if !same {
        return Err(fail("fix changed the token stream"));
    }

    let after = check(fixed)?;

    if after.gaps().len() != remaining {
        return Err(fail("fix did not close exactly the requested gaps"));
    }

    Ok(())
}

/// Quotes a path the way Git does when it holds a quote, a backslash or a
/// control character. Other bytes, including UTF-8, stay as they are.
fn quote_path(path: &str) -> String {
    let special = |c: char| c == '"' || c == '\\' || c.is_control();

    if !path.chars().any(special) {
        return path.to_owned();
    }

    let mut quoted = String::from("\"");

    for c in path.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\t' => quoted.push_str("\\t"),
            '\n' => quoted.push_str("\\n"),
            c if c.is_control() => {
                let mut buffer = [0; 4];

                for byte in c.encode_utf8(&mut buffer).bytes() {
                    let _ = write!(quoted, "\\{byte:03o}");
                }
            }
            c => quoted.push(c),
        }
    }

    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearby_insertions_share_a_hunk() {
        assert_eq!(hunks(&[2, 3, 5, 9]), [vec![2, 3, 5], vec![9]]);
    }

    #[test]
    fn paths_are_quoted_like_git() {
        assert_eq!(quote_path("src/ünï.rs"), "src/ünï.rs");
        assert_eq!(quote_path("a\"b\\c\td.rs"), "\"a\\\"b\\\\c\\td.rs\"");
        assert_eq!(quote_path("a\u{1}.rs"), "\"a\\001.rs\"");
        let diff = unified_diff("a b\".rs", "fn a() {}\nfn b() {}\n", &[2]).unwrap();
        assert!(diff.starts_with("diff --git \"a/a b\\\".rs\" \"b/a b\\\".rs\"\n"));
    }
}
