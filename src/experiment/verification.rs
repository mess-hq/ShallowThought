//! All views cross the same verification boundary before producing output.

use std::path::Path;

use super::{Error, Review, Saved, investigation, printable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerifyView {
    Summary,
    Details,
    Verbose,
    Json,
}

/// Recompute the saved result and check the rendered report. Existing callers
/// get the original audit text or the checked JSON, independent of CLI defaults.
pub fn verify(bundle: &Path, json: bool) -> Result<String, Error> {
    let view = if json {
        VerifyView::Json
    } else {
        VerifyView::Verbose
    };

    checked_report(bundle, view)
}

pub(crate) fn verify_as(bundle: &Path, view: VerifyView) -> Result<String, Error> {
    // Even a parse error can quote arbitrary bytes from a damaged record.
    // Keep that diagnostic on one line without changing public error types.
    checked_report(bundle, view).map_err(|e| Error::Invalid(excerpt(&e.to_string(), 512)))
}

fn checked_report(bundle: &Path, view: VerifyView) -> Result<String, Error> {
    let saved = Saved::open(bundle)?;
    let review = Review::saved(&saved)?;

    if view == VerifyView::Json {
        return Ok(serde_json::to_string(&saved.record)?);
    }

    if view != VerifyView::Verbose
        && let Some(finding) = review.finding()
    {
        return investigation::inspect(
            &saved.record,
            finding,
            review.failure(),
            view == VerifyView::Details,
        );
    }

    Ok(format!(
        "VERIFIED — saved evidence only\n{}",
        displayed(String::from_utf8_lossy(&saved.report).trim_end())
    ))
}

// Reports are compared byte for byte, so older formats must keep their raw
// diagnostics. Show those bytes without letting a terminal act on them.
fn displayed(report: &str) -> String {
    let mut text = String::with_capacity(report.len());

    for ch in report.chars() {
        if matches!(ch, '\n' | '\t') || printable(ch) {
            text.push(ch);
        } else {
            text.extend(ch.escape_debug());
        }
    }

    text
}

pub(super) fn excerpt(text: &str, budget: usize) -> String {
    preview(text, budget).0
}

// Escape one character at a time so a preview cannot end inside a control
// escape or a UTF-8 sequence. Report truncation separately since a claim
// can itself end with an ellipsis.
pub(super) fn preview(text: &str, budget: usize) -> (String, bool) {
    let mut out = String::new();

    for ch in text.chars() {
        let start = out.len();

        if ch == '\'' {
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
    use super::preview;

    #[test]
    fn boundaries_preserve_utf8_and_whole_escapes() {
        assert_eq!(preview("é界", 4), ("é…".into(), true));
        assert_eq!(preview("é界", 5), ("é界".into(), false));
        assert_eq!(preview("x\u{1b}y", 6), ("x…".into(), true));
        assert_eq!(preview("x\u{1b}y", 7), ("x\\u{1b}…".into(), true));
        assert_eq!(preview("\"…", 5), ("\\\"…".into(), false));
    }
}
