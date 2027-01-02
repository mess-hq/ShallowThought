//! Expose the same request serialized for the owner. Only the reviewer of a
//! replacement has an input that cannot yet be known.

use std::path::Path;

use super::super::{Error, Preview, hash, method};
use super::{Review, Role, Target, stale};
use crate::experiment::planning::desktop::Agent;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FollowUp {
    Change(String),
    Retry,
}

impl FollowUp {
    fn terms(&self) -> (Role, &str) {
        match self {
            Self::Change(note) => (Role::Change, note),
            Self::Retry => (Role::Methodology, ""),
        }
    }
}

#[derive(Debug)]
pub struct ReviewDisclosure {
    pub id: String,
    pub revision: usize,
    pub plan_sha256: String,
    pub grant: &'static str,
    pub calls: usize,
    pub seconds: u64,
    pub planner: Option<Agent>,
    pub reviewer: Agent,
    pub request: FollowUp,
    pub input: String,
    pub escaped_input: Option<String>,
    pub schema: &'static str,
    pub reviewer_instructions: &'static str,
    pub reviewer_schema: &'static str,
    pub includes_discussion: bool,
    pub includes_critique: bool,
}

impl Preview {
    pub(in crate::experiment) fn follow_up(
        home: &Path,
        review: &Review,
        target: &Target,
        request: FollowUp,
    ) -> Result<(Self, ReviewDisclosure), Error> {
        let (role, message) = request.terms();
        target.check(review, role)?;
        let preview = Self::prepare(review, home, role, message)?;
        let disclosure = preview.disclosure(request)?;
        Ok((preview, disclosure))
    }

    fn disclosure(&self, request: FollowUp) -> Result<ReviewDisclosure, Error> {
        let settings = &self.inputs.settings;

        let agent = |profile: &str, runtime| {
            Agent::configured(
                profile,
                runtime,
                self.costs.get(profile).copied().unwrap_or_default(),
            )
        };

        let primary = agent(&settings.profile, &settings.runtime)?;

        let (planner, reviewer) = match (&request, &settings.reviewer) {
            (FollowUp::Change(_), Some(other)) => {
                (Some(primary), agent(&other.profile, &other.runtime)?)
            }
            (FollowUp::Retry, None) => (None, primary),
            _ => return Err(stale()),
        };

        let input = serde_json::to_string(&self.request)?;
        let visible = crate::experiment::escape::displayed(&input);
        let discussion = self.request.discussion.as_ref();
        Ok(ReviewDisclosure {
            id: self.inputs.id.clone(),
            revision: self.stamp.revision,
            plan_sha256: self.stamp.plan_sha256.clone(),
            grant: self.inputs.role.grant(),
            calls: 1 + usize::from(planner.is_some()),
            seconds: settings.seconds,
            planner,
            reviewer,
            request,
            escaped_input: (visible != input).then_some(visible),
            input,
            schema: self.inputs.role.schema(),
            reviewer_instructions: method::INSTRUCTIONS,
            reviewer_schema: Role::Methodology.schema(),
            includes_discussion: discussion.is_some_and(|d| d.previous.is_some()),
            includes_critique: discussion.is_some_and(|d| d.methodology.is_some()),
        })
    }

    pub(in crate::experiment) fn check_target(&self, review: &Review) -> Result<(), Error> {
        if self.stamp != review.stamp() {
            return Err(stale());
        }

        Ok(())
    }

    /// A fresh probe can invalidate the disclosed inputs, never replace them.
    pub(in crate::experiment) fn verify(
        &self,
        home: &Path,
        review: &Review,
        id: &str,
    ) -> Result<(), Error> {
        self.check_target(review)?;

        if id != self.inputs.id {
            return Err(stale());
        }

        let mut fresh = Self::prepare(review, home, self.inputs.role, &self.inputs.message)?;
        fresh.inputs.id.clone_from(&self.inputs.id);

        if fresh.costs != self.costs || hash(&fresh.inputs)? != hash(&self.inputs)? {
            return Err(stale());
        }

        Ok(())
    }
}
