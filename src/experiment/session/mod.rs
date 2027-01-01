//! A private question can be edited without an owner. Only an explicit
//! planning grant hands a frozen copy to the service.
//!
//! A draft can still change and keeps only its latest revision. Planning
//! therefore starts from its own copy of the brief and never from the ID
//! alone. [`Origin`] says whether the first revision was typed here or read
//! from a file that someone else may have written.

mod brief;
pub(super) mod drafts;
#[cfg(test)]
pub(super) mod fixture;
pub(crate) mod history;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Reusable question import and export are covered by the typed client"
    )
)]
mod library;

use super::Error;
pub(super) use brief::{Brief, QuestionFile};
pub(super) use drafts::{Draft, Drafts, Origin};

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}
