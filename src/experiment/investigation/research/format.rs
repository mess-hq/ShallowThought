//! Derive both storage formats and the allowable evidence from the same
//! frozen choice. A version alone no longer distinguishes campaign modes.

use super::{MAX_TURNS, Mode, Policy, Public};
use crate::experiment::worker::Research;

pub(in crate::experiment) const PORTABLE: u32 = 10;
pub(in crate::experiment) const ADAPTIVE: u32 = 11;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fields {
    Fixed,
    Single,
    Chain,
    Brief,
    Adaptive,
}

#[derive(Clone, Copy)]
pub(in crate::experiment) struct Format {
    pub version: u32,
    fields: Fields,
}

impl Format {
    pub fn for_policy(policy: Option<&Policy>) -> Self {
        match policy {
            None => Self {
                version: 6,
                fields: Fields::Fixed,
            },
            Some(policy) => Self::new(&policy.public, policy.runtime.research()),
        }
    }

    pub(super) fn new(public: &Public, registration: Option<Research>) -> Self {
        let (fields, historical) = match (public.policy, public.synthesis) {
            (None, _) => (Fields::Single, 7),
            (Some(Mode::ChallengeV1), None) => (Fields::Chain, 8),
            (Some(Mode::ChallengeV1), Some(_)) => (Fields::Brief, 9),
            (Some(Mode::AdaptiveV1), _) => (Fields::Adaptive, ADAPTIVE),
        };

        let version = match registration {
            Some(Research::Codex) => historical,
            Some(Research::Portable) if fields == Fields::Adaptive => ADAPTIVE,
            Some(Research::Portable) => PORTABLE,
            // A malformed record may reach the shape check before validation.
            None => 0,
        };

        Self { version, fields }
    }

    pub fn challenges(self) -> bool {
        matches!(
            self.fields,
            Fields::Chain | Fields::Brief | Fields::Adaptive
        )
    }

    pub fn adaptive(self) -> bool {
        self.fields == Fields::Adaptive
    }

    pub fn brief(self) -> bool {
        self.fields == Fields::Brief
    }

    /// Publication requires the checkpoint. Its own verifier also checks
    /// the terminal history and refuses ready or outstanding attempts.
    pub fn permits(
        self,
        single: bool,
        turns: usize,
        decisions: bool,
        synthesis: bool,
        published: bool,
    ) -> bool {
        self.version != 0
            && (!single || self.fields == Fields::Single)
            && (self.challenges() || (turns == 0 && !decisions))
            && turns
                <= if self.adaptive() {
                    super::director::ATTEMPTS
                } else {
                    MAX_TURNS
                }
            && (!synthesis || self.brief())
            && (!published || !self.brief() || synthesis)
    }
}
