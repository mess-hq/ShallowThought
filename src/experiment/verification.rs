//! All views cross the same verification boundary before producing output.

use std::path::Path;

use super::escape::displayed;
use super::{Error, Review, Saved, investigation};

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

    verify_as(bundle, view)
}

pub(crate) fn verify_as(bundle: &Path, view: VerifyView) -> Result<String, Error> {
    let saved = Saved::open(bundle)?;
    let review = Review::saved(&saved)?;

    if view == VerifyView::Json {
        return Ok(serde_json::to_string(&saved.record)?);
    }

    if view != VerifyView::Verbose
        && let Some(finding) = review.finding()
    {
        let text = investigation::inspect(
            &saved.record,
            finding,
            review.failure(),
            view == VerifyView::Details,
        )?;
        return Ok(displayed(&text));
    }

    Ok(format!(
        "VERIFIED — saved evidence only\n{}",
        displayed(String::from_utf8_lossy(&saved.report).trim_end())
    ))
}
