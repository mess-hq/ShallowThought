//! What a person reads before saving. A shared entry names everything that
//! uses it, because one edit here reaches all of them.

use super::{Environment, Listed, Setup};
use crate::experiment::{escape::diagnostic, worker::Installation};

const PATH_LIMIT: usize = 4096;

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Settings previews report every affected profile, role and pool"
    )
)]
impl Setup {
    /// Show the exact path and version even on a first save.
    pub fn cli_changes(&self) -> Vec<String> {
        let (before, after) = (&self.before, &self.after);
        let mut lines = Vec::new();

        for (provider, cli) in &after.providers {
            let label = provider.info().label;

            match before.providers.get(provider) {
                Some(old) if old == cli => continue,
                Some(old) => {
                    lines.push(format!("{label} CLI · {} → {}", located(old), located(cli)));
                }
                None => lines.push(format!("New {label} CLI · {}", located(cli))),
            }

            let shared: Vec<_> = before
                .agents
                .iter()
                .filter(|(_, listed)| listed.profile.provider == *provider)
                .map(|(name, _)| self.reach(name))
                .collect();
            lines.extend(affects(&shared));
        }

        lines
    }

    /// One line per difference from the file. Empty means nothing to save.
    pub fn changes(&self) -> Vec<String> {
        let (before, after) = (&self.before, &self.after);
        let mut lines = self.cli_changes();

        for (name, listed) in &after.agents {
            match before.agents.get(name) {
                Some(old) if old == listed => {}
                Some(old) if old.profile == listed.profile => {
                    lines.push(format!("{name} · {}", noted(listed)));
                }
                Some(old) => {
                    lines.push(format!(
                        "{name} · {} → {}",
                        old.profile.describe(),
                        assigned(listed)
                    ));
                    lines.extend(affects(&self.users(name)));
                }
                None => lines.push(format!("New profile {name} · {}", assigned(listed))),
            }
        }

        for (name, pool) in &after.pools {
            match before.pools.get(name) {
                Some(old) if old == pool => {}
                Some(old) => lines.push(format!(
                    "Pool {name} · {} → {}",
                    old.describe(),
                    pool.describe()
                )),
                None => lines.push(format!("New pool {name} · {}", pool.describe())),
            }
        }

        lines.extend(moved("Planner", before.planner(), after.planner(), "none"));
        lines.extend(moved(
            "Reviewer",
            before.roles.methodology_reviewer.as_deref(),
            after.roles.methodology_reviewer.as_deref(),
            "follows planner",
        ));
        lines.extend(moved(
            "Active pool",
            before.research_pool(),
            after.research_pool(),
            "none",
        ));

        if before.max_elapsed_seconds != after.max_elapsed_seconds {
            lines.push(format!("Limit · {} seconds", self.seconds()));
            lines.push("  Also limits every campaign that uses these defaults".into());
        }

        lines
    }

    /// A profile with its private rating and note, for local prompts only.
    pub fn describe(&self, name: &str) -> String {
        match self.after.agents.get(name) {
            Some(listed) => format!("{name} · {}", assigned(listed)),
            None => format!("{name} · not in [agents]"),
        }
    }

    pub fn describe_pool(&self) -> String {
        let active = self.active_pool();

        match active.and_then(|name| Some((name, self.pools().get(name)?))) {
            Some((name, pool)) => format!("{name} · {}", pool.describe()),
            None => "none active".into(),
        }
    }

    /// Profiles that would be saved for later, without a role.
    pub fn spares(&self) -> Vec<String> {
        self.after
            .agents
            .keys()
            .filter(|name| !self.after.roles.refers(name))
            .map(|name| self.describe(name))
            .collect()
    }

    /// Everything that would use this profile once the edit is saved.
    pub(super) fn users(&self, name: &str) -> Vec<String> {
        let env: &Environment = &self.after;
        let planner = env.planner() == Some(name);

        let reviewer = match env.roles.methodology_reviewer.as_deref() {
            Some(pinned) => pinned == name,
            None => planner,
        };

        [
            (planner, "planner"),
            (reviewer, "reviewer"),
            (env.campaign_worker() == Some(name), "campaign worker"),
        ]
        .into_iter()
        .filter(|(uses, _)| *uses)
        .map(|(_, role)| role.to_owned())
        .chain(
            env.pools
                .iter()
                .filter(|(_, pool)| pool.agents.iter().any(|agent| agent == name))
                .map(|(pool, _)| format!("pool {pool}")),
        )
        .collect()
    }

    pub fn reach(&self, name: &str) -> String {
        let users = self.users(name);

        if users.is_empty() {
            return name.into();
        }

        format!("{name} ({})", users.join(", "))
    }
}

fn affects(users: &[String]) -> Option<String> {
    (!users.is_empty()).then(|| format!("  Also affects {}", users.join(", ")))
}

fn moved(label: &str, old: Option<&str>, new: Option<&str>, unset: &str) -> Option<String> {
    (old != new).then(|| {
        format!(
            "{label} · {} → {}",
            old.unwrap_or(unset),
            new.unwrap_or(unset)
        )
    })
}

fn located(cli: &Installation) -> String {
    format!(
        "{} at {}",
        cli.cli_version,
        diagnostic(&cli.executable, PATH_LIMIT)
    )
}

fn assigned(listed: &Listed) -> String {
    format!("{} · {}", listed.profile.describe(), noted(listed))
}

fn noted(listed: &Listed) -> String {
    let mut text = format!("cost {}", listed.note.cost.name());

    if let Some(note) = &listed.note.description {
        text.push_str(&format!(" · {note}"));
    }

    text
}
