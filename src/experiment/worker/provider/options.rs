//! Optional model settings. Each adapter declares what its CLI takes and
//! the values confirmed for an exact model. Setup, the private file and
//! every display read the same declaration. Native arguments stay in the
//! adapter.

use serde::{Deserialize, Serialize};

use super::{claude, codex};

/// One typed field per option. An absent field is never written, not even
/// as null, because saved drafts and plan IDs compare the exact bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Options {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<codex::Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<claude::Effort>,
}

impl Options {
    pub fn empty(&self) -> bool {
        *self == Self::default()
    }
}

/// How people see and change one of those fields.
pub(in crate::experiment) struct Setting {
    /// The key under `options`, in the private file and in every export.
    pub key: &'static str,
    /// What opens it in setup, beside the N, M, C and T of every profile.
    pub letter: &'static str,
    pub label: &'static str,
    /// How a preview introduces the value. The CLI or a managed policy can
    /// still apply another one, so it must not promise an effect. A saved
    /// report uses it too, so it is fixed together with `reported`.
    pub(in crate::experiment::worker) phrase: &'static str,
    /// Whether a saved report names it. Replay compares reports byte for
    /// byte, so this is fixed once evidence with the option exists.
    pub(in crate::experiment::worker) reported: bool,
    /// The values confirmed for one exact model, weakest first.
    pub choices: fn(&str) -> Vec<&'static str>,
    pub get: fn(&Options) -> Option<&'static str>,
    pub(in crate::experiment::worker) set: fn(&mut Options, Option<&str>),
}

impl Setting {
    pub(super) fn describe(&self, options: &Options) -> Option<String> {
        (self.get)(options).map(|value| format!("{} {value}", self.phrase))
    }
}
