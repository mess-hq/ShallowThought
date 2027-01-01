//! A pool lists eligible research agents in a fixed order. Its members and
//! limit travel with a draft. Ratings and notes stay in the operator file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Error, Preferences, invalid, profile_name};
use crate::experiment::worker::{Options, Profile, Provider, reviewable};

const DESCRIPTION_LIMIT: usize = 160;

/// What the operator expects one call to cost relative to the others. It
/// says nothing about quality, usage or money, and unknown is never free.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub(in crate::experiment) enum Cost {
    Low,
    Medium,
    High,
    #[default]
    Unknown,
}

impl Cost {
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Unknown => "unknown",
        }
    }
}

/// Private words about a profile. They never select or authorize anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::experiment) struct Note {
    pub cost: Cost,
    pub description: Option<String>,
}

/// One `[agents.NAME]` table. Only its profile is portable.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "Entry")]
pub(in crate::experiment) struct Listed {
    pub profile: Profile,
    pub note: Note,
}

impl Listed {
    pub fn valid(&self) -> bool {
        self.profile.valid()
            && self.note.description.as_ref().is_none_or(|text| {
                text.len() <= DESCRIPTION_LIMIT
                    && !text.trim().is_empty()
                    && !text.contains(['\n', '\t'])
                    && reviewable(text)
            })
    }
}

impl From<Profile> for Listed {
    fn from(profile: Profile) -> Self {
        Self {
            profile,
            note: Note::default(),
        }
    }
}

impl From<Entry> for Listed {
    fn from(entry: Entry) -> Self {
        Self {
            profile: Profile {
                provider: entry.provider,
                model: entry.model,
                options: entry.options,
            },
            note: Note {
                cost: entry.cost,
                description: entry.description,
            },
        }
    }
}

// Flattening a profile would accept misspelled keys, so name each field.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    provider: Provider,
    model: String,
    #[serde(default)]
    options: Options,
    #[serde(default)]
    cost: Cost,
    description: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment) struct Pool {
    pub agents: Vec<String>,
    #[serde(default = "one")]
    pub max_parallel: u32,
}

impl Pool {
    /// Two aliases of one assignment would look like independent agents.
    pub fn check(&self, catalog: &BTreeMap<String, Profile>) -> Result<(), String> {
        if self.agents.is_empty() {
            return Err("list at least one agent".into());
        }

        if self.max_parallel == 0 {
            return Err("max_parallel must be at least 1".into());
        }

        let mut seen: Vec<(&str, &Profile)> = Vec::new();

        for (index, name) in self.agents.iter().enumerate() {
            let profile = catalog
                .get(name)
                .filter(|_| profile_name(name))
                .ok_or_else(|| format!("member {} is not in [agents]", index + 1))?;

            if let Some((other, _)) = seen.iter().find(|(n, p)| n == name || *p == profile) {
                return Err(if other == name {
                    format!("{name} is listed twice")
                } else {
                    format!("{other} and {name} are the same assignment")
                });
            }

            seen.push((name, profile));
        }

        Ok(())
    }

    pub fn describe(&self) -> String {
        format!(
            "{} · up to {} at once",
            self.agents.join(", "),
            self.max_parallel
        )
    }
}

fn one() -> u32 {
    1
}

impl Preferences {
    /// A reused name alone proves nothing. The rating belongs to exactly
    /// the provider, model and options that the operator rated.
    pub fn note(&self, name: &str, profile: &Profile) -> Note {
        self.env
            .agents
            .get(name)
            .filter(|listed| listed.profile == *profile)
            .map(|listed| listed.note.clone())
            .unwrap_or_default()
    }

    pub fn cost(&self, name: &str) -> Cost {
        self.selected
            .agents
            .get(name)
            .or_else(|| self.env.profile(name))
            .map_or(Cost::Unknown, |profile| self.note(name, profile).cost)
    }

    /// One picker line. The note is the operator's own and stays local.
    #[cfg(test)]
    pub fn introduce(&self, name: &str) -> String {
        let Some(profile) = self.known().remove(name) else {
            return format!("{name} · unavailable");
        };
        let note = self.note(name, &profile);
        let mut line = format!(
            "{name} · {} · cost rating {}",
            profile.describe(),
            note.cost.name()
        );

        if let Some(text) = note.description {
            line.push_str(&format!(" · {text}"));
        }

        line
    }

    /// Every selected agent's rating, for a preview to show beside it.
    pub fn costs(&self) -> BTreeMap<String, Cost> {
        self.selected
            .agents
            .keys()
            .map(|name| (name.clone(), self.cost(name)))
            .collect()
    }

    /// The saved meaning of a pool wins, as it does for a profile.
    pub fn pools(&self) -> BTreeMap<String, Pool> {
        let mut pools = self.env.pools.clone();
        pools.extend(self.selected.pools.clone());
        pools
    }

    /// Keep every member, even one this machine cannot start. The person
    /// decides whether to ask the others.
    pub fn choose_pool(&mut self, name: &str) -> Result<(), Error> {
        let pool = self
            .pools()
            .remove(name)
            .ok_or_else(|| invalid("no such research pool"))?;
        let mut next = self.selected.clone();
        next.agents = self.known();
        next.pools = BTreeMap::from([(name.to_owned(), pool)]);
        next.roles.research_pool = Some(name.to_owned());
        next.prune();
        next.check_pool()?;
        self.selected = next;
        Ok(())
    }

    /// A draft without a pool uses the operator's default. A pool that
    /// would give a saved name another meaning needs an explicit choice.
    pub fn adopt_pool(&mut self) -> bool {
        if self.selected.pool().is_some() {
            return true;
        }

        let Some(name) = self.env.research_pool().map(str::to_owned) else {
            return false;
        };

        let conflict = self.env.pools.get(&name).is_none_or(|pool| {
            pool.agents.iter().any(|agent| {
                self.selected
                    .agents
                    .get(agent)
                    .is_some_and(|p| Some(p) != self.env.profile(agent))
            })
        });

        !conflict && self.choose_pool(&name).is_ok()
    }

    /// Both the saved limit and this machine's limit for the same pool
    /// apply. Without a local pool, run one agent at a time.
    pub fn parallel(&self) -> Option<u32> {
        let (name, pool) = self.selected.pool()?;
        let local = self.env.pools.get(name).map_or(1, |p| p.max_parallel);
        Some(pool.max_parallel.min(local))
    }
}
