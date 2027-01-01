//! The pool as a person sees it before choosing. Reading it checks local
//! settings only and spends no call.

use std::ffi::OsString;
use std::path::Path;

use super::super::{Error, invalid, planning};
use crate::experiment::{
    definition::agents::{Cost, DraftSettings, Seat},
    process,
};

/// Holds the settings behind every displayed row. The preview and grant use
/// these values, so an answer can never pick up a later meaning of a name.
pub(in crate::experiment) struct Roster {
    pub(super) settings: DraftSettings,
    pub(super) path: OsString,
    pub(super) pool: String,
    pub(super) limit: u32,
    pub(super) agents: Vec<Candidate>,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Pool selection is a separate client action")
)]
impl Roster {
    /// Nothing is chosen for the person. None means they first need a pool.
    pub fn load(home: &Path, draft: &str) -> Result<Option<Self>, Error> {
        Self::read(home, draft, process::search_path())
    }

    pub(super) fn read(home: &Path, draft: &str, path: OsString) -> Result<Option<Self>, Error> {
        let settings = DraftSettings::research(home, &planning::open(home)?, draft)?;
        let preferences = &settings.preferences;
        let Some((pool, listed)) = preferences.selected.pool() else {
            return Ok(None);
        };
        let agents: Vec<_> = listed
            .agents
            .iter()
            .filter_map(|name| {
                let profile = preferences.selected.agents.get(name)?;
                let note = preferences.note(name, profile);
                Some(Candidate {
                    name: name.clone(),
                    assignment: profile.describe(),
                    cost: note.cost,
                    note: note.description,
                    problem: preferences
                        .ready(Seat::Research(name), &path)
                        .err()
                        .map(|e| e.to_string()),
                })
            })
            .collect();
        Ok(Some(Self {
            pool: pool.into(),
            limit: preferences.parallel().unwrap_or(1),
            agents,
            path,
            settings,
        }))
    }

    /// Read everything again once a person has answered. Nothing stays
    /// locked while they think, so another terminal may have moved it.
    pub fn moved(&self, home: &Path) -> Result<Option<String>, Error> {
        let now = Self::read(home, &self.settings.draft, self.path.clone())?;

        let same = now.as_ref().is_some_and(|now| {
            self.settings.same_source(&now.settings)
                && self
                    .agents
                    .iter()
                    .map(|a| &a.problem)
                    .eq(now.agents.iter().map(|a| &a.problem))
        });

        Ok((!same).then(|| self.changes(now.as_ref())))
    }

    /// Take numbers, names or `all`, and keep the pool's order. Refuse the
    /// whole answer when any part of it cannot be asked.
    pub fn choose(&self, answer: &str) -> Result<Vec<String>, Error> {
        let words: Vec<_> = answer
            .split([' ', ',', '\t'])
            .filter(|word| !word.is_empty())
            .collect();
        let mut chosen = vec![false; self.agents.len()];

        if words == ["all"] {
            chosen.fill(true);
        } else {
            for word in words {
                let index = self
                    .find(word)
                    .ok_or_else(|| invalid(&format!("{word:?} is not in this pool")))?;

                if std::mem::replace(&mut chosen[index], true) {
                    return Err(invalid(&format!(
                        "{} is listed twice",
                        self.agents[index].name
                    )));
                }
            }
        }

        let agents: Vec<_> = self
            .agents
            .iter()
            .zip(chosen)
            .filter_map(|(agent, chosen)| chosen.then_some(agent))
            .collect();

        if let Some(reason) = agents.iter().find_map(|a| a.problem.as_deref()) {
            return Err(invalid(&format!(
                "{reason}. Nothing was dropped. Choose again"
            )));
        }

        if agents.len() > super::terms::MAX_AGENTS {
            return Err(invalid(&format!(
                "one round can ask at most {} agents",
                super::terms::MAX_AGENTS
            )));
        }

        Ok(agents.into_iter().map(|a| a.name.clone()).collect())
    }

    fn find(&self, word: &str) -> Option<usize> {
        self.agents
            .iter()
            .position(|a| a.name == word)
            .or_else(|| word.parse::<usize>().ok()?.checked_sub(1))
            .filter(|&index| index < self.agents.len())
    }
}

pub(super) struct Candidate {
    pub name: String,
    pub assignment: String,
    pub cost: Cost,
    pub note: Option<String>,
    pub problem: Option<String>,
}
