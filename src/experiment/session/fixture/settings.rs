//! Explicit catalogue edits. The shared writer still owns validation,
//! conflict detection, and atomic publication.

use serde::Deserialize;

use super::{Client, Error, grants::Offer, invalid};
use crate::experiment::{
    definition::agents::{Conflicts, Cost, DraftSettings, Need, Pool, Role, Scope, Setup, Status},
    process,
    worker::{Profile, Provider},
};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SetupChange {
    Install {
        provider: Provider,
        executable: String,
        version: String,
    },
    Add {
        name: Option<String>,
        profile: Profile,
    },
    Reassign {
        name: String,
        profile: Profile,
    },
    Option {
        name: String,
        key: String,
        value: Option<String>,
    },
    Planner(String),
    Reviewer(Option<String>),
    Limit(u64),
    Rate {
        name: String,
        cost: Cost,
    },
    Note {
        name: String,
        text: Option<String>,
    },
    Pool {
        name: String,
        pool: Pool,
    },
}

impl SetupChange {
    fn apply(self, setup: &mut Setup) -> Result<(), Error> {
        match self {
            Self::Install {
                provider,
                executable,
                version,
            } => {
                if !Setup::runnable(&executable) {
                    return Err(invalid("executable unavailable"));
                }

                setup.install(provider, &executable, &version)
            }
            Self::Add { name, profile } => {
                let old = setup.add(profile, &Default::default())?;

                if let Some(new) = name {
                    setup.rename(&old, &new)?;
                }

                Ok(())
            }
            Self::Reassign { name, profile } => setup.reassign(&name, profile),
            Self::Option { name, key, value } => {
                let profile = setup.profile(&name).unwrap();
                let option = setup
                    .settings(&name)
                    .into_iter()
                    .find(|option| option.key == key)
                    .ok_or_else(|| invalid("unsupported setting"))?;
                let changed = profile
                    .with(option, value.as_deref())
                    .ok_or_else(|| invalid("value unavailable for this model"))?;
                setup.reassign(&name, changed)
            }
            Self::Planner(name) => setup.choose(Role::Planner, Some(&name)),
            Self::Reviewer(name) => setup.choose(Role::Reviewer, name.as_deref()),
            Self::Limit(seconds) => setup.limit(seconds),
            Self::Rate { name, cost } => setup.rate(&name, cost),
            Self::Note { name, text } => setup.note(&name, text.as_deref()),
            Self::Pool { name, pool } => setup.activate(&name, pool),
        }
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
pub(super) struct Preferences {
    planner: Option<String>,
    reviewer: Option<String>,
    pool: Option<String>,
    restore: bool,
    remember: bool,
    replace: bool,
}

pub(super) struct Change {
    draft: DraftSettings,
    scope: Scope,
}

impl Change {
    pub(super) fn describe(&self) -> String {
        let p = &self.draft.preferences;
        let mut lines = vec![
            p.selected.describe(Role::Planner),
            p.selected.describe(Role::Reviewer),
            p.selected.describe_pool(),
        ];
        lines.extend(p.conflicts());
        lines.join("\n")
    }

    pub(super) fn save(self, client: &Client) -> Result<String, Error> {
        let mut db = client.drafts.history()?.unwrap();
        self.draft.save(&mut db, self.scope)?;
        Ok(self.draft.draft)
    }
}

impl Client {
    pub(super) fn pools(&self) -> Result<String, Error> {
        let db = self.drafts.history()?.unwrap();
        let p = DraftSettings::load(&self.home, &db, &self.draft().id)?.preferences;
        let mut lines = Vec::new();

        for (name, pool) in p.pools() {
            lines.push(name);
            for agent in pool.agents {
                lines.push(p.introduce(&agent));
            }
        }

        Ok(lines.join("\n"))
    }

    pub(super) fn inventory(&self) -> Result<String, Error> {
        let path = process::search_path();
        let setup = Setup::open(&self.home)?;
        let installed = Setup::discover(&path)?;
        let missing: Vec<_> = Setup::providers()
            .iter()
            .filter_map(|provider| match setup.status(*provider, &path) {
                Status::Missing { executable } => Some(executable),
                _ => None,
            })
            .collect();
        Ok(serde_json::json!({
            "missing": missing,
            "installed": installed,
            "usable": setup.usable(&path),
            "names":setup.names(),
            "pool":setup.describe_pool(),
            "spares":setup.spares(),
            "planner":setup.planner(),
            "reviewer":setup.reviewer(),
            "blocker":setup.blocker(&path),
        })
        .to_string())
    }

    pub(super) fn setup(&mut self, changes: Vec<SetupChange>) -> Result<String, Error> {
        let mut setup = Setup::open(&self.home)?;

        for change in changes {
            change.apply(&mut setup)?;
        }

        self.offer(Offer::Setup(Box::new(setup)))
    }

    pub(super) fn preferences(&mut self, changes: Preferences) -> Result<String, Error> {
        let db = self.drafts.history()?.unwrap();
        let path = process::search_path();
        let id = &self.draft().id;

        let need = match (&changes.planner, &changes.reviewer) {
            (Some(_), None) => Need::Planner,
            (None, Some(_)) => Need::Reviewer,
            _ => Need::Both,
        };

        let mut draft = DraftSettings::preview(&self.home, &db, id, need, &path)?;
        let p = &mut draft.preferences;

        if changes.restore {
            p.restore();
            p.resolve_single(Need::Both, &path)?;
        }

        if let Some(name) = changes.planner {
            p.choose(Role::Planner, Some(name))?;
        }

        if let Some(name) = changes.reviewer {
            p.choose(Role::Reviewer, (name != "same").then_some(name))?;
        }

        if let Some(name) = changes.pool {
            p.choose_pool(&name)?;
        } else {
            for role in need.roles() {
                p.ready(*role, &path)?;
            }
        }

        let scope = match (changes.remember, changes.replace) {
            (false, _) => Scope::Investigation,
            (true, false) => Scope::Remember(Conflicts::Refuse),
            (true, true) => Scope::Remember(Conflicts::Replace),
        };

        self.offer(Offer::Preferences(Box::new(Change { draft, scope })))
    }
}
