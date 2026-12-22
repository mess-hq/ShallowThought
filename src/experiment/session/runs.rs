//! The only way a session reaches managed runs.

use std::io::Write;
use std::sync::atomic::AtomicBool;

use super::super::service;
use super::{Error, Input, Source};

/// Existing managed runs. A session can show one but never changes it.
pub(super) trait Runs {
    /// `None` when there are none yet.
    fn recent(&self) -> Result<Option<String>, Error>;

    fn check(&self, id: &str) -> Result<(), Error>;

    fn attach<S: Source>(
        &self,
        id: &str,
        input: &mut Input<S>,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> Result<(), Error>;
}

pub(super) struct Managed;

impl Runs for Managed {
    fn recent(&self) -> Result<Option<String>, Error> {
        service::recent()
    }

    fn check(&self, id: &str) -> Result<(), Error> {
        service::check(id)
    }

    fn attach<S: Source>(
        &self,
        id: &str,
        input: &mut Input<S>,
        out: &mut impl Write,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        service::observe(id, input, out, cancel)
    }
}
