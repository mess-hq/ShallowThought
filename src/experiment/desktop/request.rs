//! Setup is an action only for a verified draft without a usable assignment.
//! No draft or preview is manufactured just to show recipients on first launch.

use std::ffi::OsStr;

use super::{Agent, Desktop, Disclosure, Error, Setup, stale};
use crate::experiment::{
    definition::agents::{DraftSettings, Need, Preferences, Role},
    planning::desktop::question_calls,
    process,
};

#[derive(Debug, Default)]
pub enum Request {
    #[default]
    Blocked,
    Setup(SetupNeed),
    Empty(Recipients),
    Offer(Box<Disclosure>),
}

#[derive(Debug)]
pub enum SetupNeed {
    FirstAgent,
    Repair(String),
}

#[derive(Debug)]
pub struct Recipients {
    pub planner: Agent,
    pub reviewer: Agent,
    pub seconds: u64,
    pub calls: usize,
}

impl Desktop {
    pub fn request(&mut self) -> Result<Request, Error> {
        self.verify()?;

        if Setup::absent(&self.home)? {
            return Ok(Request::Setup(SetupNeed::FirstAgent));
        }

        let path = process::search_path();

        let preferences = if let Some(cursor) = &self.cursor {
            let db = self.drafts.history()?.ok_or_else(stale)?;
            DraftSettings::preview(&self.home, &db, cursor.draft_id(), Need::Both, &path)?
                .preferences
        } else {
            let mut settings = Preferences::load(&self.home)?;
            settings.resolve_single(Need::Both, &path)?;
            settings
        };

        if !preferences.has_profiles() {
            return Ok(Request::Setup(SetupNeed::FirstAgent));
        }

        process::search_dirs(&path)?;

        if let Some(why) = repair(&preferences, &path)? {
            return Ok(Request::Setup(SetupNeed::Repair(why)));
        }

        if !self.text().trim().is_empty() {
            return self.prepare().map(|offer| Request::Offer(Box::new(offer)));
        }

        let agent = |role: Role| {
            let (name, op, _) = preferences.operator(role, &path)?;
            let runtime = op.runtime().map_err(|e| Error::Invalid(e.into()))?;
            Agent::configured(name, &runtime, preferences.cost(name))
        };

        Ok(Request::Empty(Recipients {
            planner: agent(Role::Planner)?,
            reviewer: agent(Role::Reviewer)?,
            seconds: preferences.seconds(),
            calls: question_calls(),
        }))
    }
}

fn repair(settings: &Preferences, path: &OsStr) -> Result<Option<String>, Error> {
    for &role in Need::Both.roles() {
        if let Err(reason) = settings.operator(role, path) {
            return Ok(Some(reason.to_string()));
        }

        // A local login configuration error isn't a missing installation.
        settings.ready(role, path)?;
    }

    Ok(None)
}
