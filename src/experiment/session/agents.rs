//! Local preference prompts. A save returns to disclosure and cannot grant
//! a call. All choices, validation and persistence live in the library.

use std::ffi::OsStr;
use std::io::Write;
use std::sync::atomic::Ordering;

use super::{CARET, Leave, Origin, Runs, Session, Source, Step, problem};
use crate::experiment::definition::agents::{
    Conflicts, DraftSettings, Need, Preferences, Role, Scope, Setup,
};

const CANCELLED: &str = "Agent settings unchanged. No work authorized.\n";

enum Action {
    Resolve,
    Change(Role),
    Pool,
    Restore,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// A request needs one or both roles. Without a need, it asks only
    /// that a research pool is chosen.
    pub(super) fn agents(
        &mut self,
        id: &str,
        need: Option<Need>,
        edit: bool,
        unavailable: &str,
    ) -> Step<bool> {
        let Some(mut db) = self.drafts.history()? else {
            return Ok(false);
        };
        let path = self.path.clone();

        let home = &self.library.home;

        let settings = match need {
            Some(need) => DraftSettings::preview(home, &db, id, need, &path),
            None => DraftSettings::research(home, &db, id),
        };

        let mut draft = match settings {
            Ok(p) => p,
            Err(e) => {
                let advice = if Setup::absent(home).unwrap_or(false) {
                    " Run tho setup to add an agent. The draft is safe."
                } else {
                    ""
                };

                let reason = problem(unavailable, &e);
                self.show(&format!("{reason}{advice}\n"))?;
                return Ok(false);
            }
        };

        let preview = &mut draft.preferences;
        let roles = need.map_or(&[][..], Need::roles);
        let ready = roles.iter().all(|&role| preview.ready(role, &path).is_ok())
            && (need.is_some() || preview.selected.pool().is_some());

        if ready && !edit {
            return Ok(true);
        }

        let imported = matches!(self.drafts.load(id)?.origin, Origin::File { .. });

        let action = if edit {
            self.agent_action(preview, imported)?
        } else if need.is_some() {
            Some(Action::Resolve)
        } else {
            Some(Action::Pool)
        };

        let proceed = match action {
            Some(Action::Resolve) => true,
            Some(Action::Restore) => {
                preview.restore();
                need.map_or(Ok(()), |need| preview.resolve_single(need, &path))?;
                true
            }
            Some(Action::Pool) => self.choose_pool(preview)?,
            Some(Action::Change(role)) => self.choose_profile(preview, role, &path)?,
            None => false,
        };

        if !proceed {
            self.show(CANCELLED)?;
            return Ok(ready);
        }

        for &role in roles {
            let Err(error) = preview.ready(role, &path) else {
                continue;
            };
            self.show(&format!("{}\n", problem(unavailable, &error)))?;

            if !self.choose_profile(preview, role, &path)? {
                self.show(CANCELLED)?;
                return Ok(false);
            }
        }

        let restore = matches!(action, Some(Action::Restore));
        let Some(scope) = self.agent_scope(preview, imported, restore)? else {
            self.show(CANCELLED)?;
            return Ok(ready);
        };

        if self.cancel.load(Ordering::Relaxed) {
            return Err(Leave::Quit);
        }

        match draft.save(&mut db, scope) {
            Ok(()) => {
                self.show("Agent settings saved. No work authorized.\n")?;
                Ok(true)
            }
            Err(e) => {
                self.show(&format!("{}\n", problem("Cannot apply agent settings", &e)))?;
                Ok(false)
            }
        }
    }

    fn agent_action(&mut self, preview: &Preferences, imported: bool) -> Step<Option<Action>> {
        let mut prompt = format!(
            "{}\n[1] Change planner\n[2] Change methodology reviewer",
            assignments(preview)
        );
        let pools = !preview.pools().is_empty();

        // Restore keeps its earlier number when there is no pool to offer.
        let restore = if pools { "4" } else { "3" };

        if pools {
            prompt.push_str("\n[3] Change research pool");
        }

        if imported {
            prompt.push_str(&format!(
                "\n[{restore}] Restore from my defaults (copy once)"
            ));
        }

        prompt.push_str("\n[Enter] Cancel");
        let answer = self.ask(&prompt, CARET)?.trim().to_ascii_lowercase();
        Ok(match answer.as_str() {
            "1" | "planner" => Some(Action::Change(Role::Planner)),
            "2" | "reviewer" => Some(Action::Change(Role::Reviewer)),
            "3" | "pool" if pools => Some(Action::Pool),
            key if imported && (key == restore || key == "restore") => Some(Action::Restore),
            _ => None,
        })
    }

    // Name every member and its model. Two options on one model stay
    // recognizable, and a saved meaning never hides behind a name.
    fn choose_pool(&mut self, preview: &mut Preferences) -> Step<bool> {
        let pools: Vec<_> = preview.pools().into_iter().collect();

        if pools.is_empty() {
            self.show("No research pools. Add [pools.NAME] to private environment.toml, or a pool under More options in tho setup. The draft is safe.\n")?;
            return Ok(false);
        }

        let mut prompt = "Choose a research pool".to_owned();

        for (index, (name, pool)) in pools.iter().enumerate() {
            prompt.push_str(&format!("\n[{}] {name} · {}", index + 1, pool.describe()));

            for agent in &pool.agents {
                prompt.push_str(&format!("\n    {}", preview.introduce(agent)));
            }
        }

        prompt.push_str("\n[Enter] Cancel");
        let answer = self.ask(&prompt, CARET)?;
        let answer = answer.trim();
        let by_number = answer
            .parse::<usize>()
            .ok()
            .and_then(|n| pools.get(n.checked_sub(1)?));
        let Some((name, _)) = by_number.or_else(|| pools.iter().find(|(name, _)| name == answer))
        else {
            return Ok(false);
        };

        if let Err(error) = preview.choose_pool(name) {
            self.show(&format!("{}\n", problem("Pool unavailable", &error)))?;
            return Ok(false);
        }

        Ok(true)
    }

    fn choose_profile(
        &mut self,
        preview: &mut Preferences,
        role: Role,
        path: &OsStr,
    ) -> Step<bool> {
        let mut names = vec![];
        let mut prompt = format!("Choose a profile for {}", role.label());

        if role == Role::Reviewer && preview.ready(Role::Planner, path).is_ok() {
            names.push(None);
            prompt.push_str("\n[1] Same as planner");
        }

        for name in preview.choices(path).into_keys() {
            prompt.push_str(&format!(
                "\n[{}] {}",
                names.len() + 1,
                preview.introduce(&name)
            ));
            names.push(Some(name));
        }

        if names.is_empty() {
            self.show(
                "No eligible profiles. Run tho setup to add or repair one. The draft is safe.\n",
            )?;
            return Ok(false);
        }

        prompt.push_str("\n[Enter] Cancel");
        let answer = self.ask(&prompt, CARET)?;
        let choice = answer
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|n| names.get(n))
            .or_else(|| {
                names
                    .iter()
                    .find(|name| name.as_deref() == Some(answer.trim()))
            });
        let Some(name) = choice else { return Ok(false) };
        preview.choose(role, name.clone())?;
        Ok(true)
    }

    fn agent_scope(
        &mut self,
        preview: &Preferences,
        imported: bool,
        restore: bool,
    ) -> Step<Option<Scope>> {
        let choices = if restore {
            "[1] Copy these defaults to this investigation only\n[Enter] Cancel"
        } else if imported {
            "[1] Use for this investigation only\n[2] Also update my defaults\n[3] Cancel"
        } else {
            "[1] Apply and remember as my defaults\n[2] Use for this investigation only\n[3] Cancel"
        };

        let prompt = format!(
            "{}\nPreferences only. No calls or file exports.\n{choices}",
            assignments(preview)
        );
        let answer = self.ask(&prompt, CARET)?;

        let remember = match answer.trim() {
            "1" => !imported,
            "2" if !restore => imported,
            _ => return Ok(None),
        };

        if !remember {
            return Ok(Some(Scope::Investigation));
        }

        let conflicts = preview.conflicts();

        if conflicts.is_empty() {
            return Ok(Some(Scope::Remember(Conflicts::Refuse)));
        }

        let question = format!(
            "Profile name conflict in private defaults\n{}\nReplacing a profile also affects other roles or workers using its name.\nType replace to replace these definitions, or press Enter to cancel.",
            conflicts.join("\n")
        );

        if self.ask(&question, CARET)?.trim() != "replace" {
            return Ok(None);
        }

        Ok(Some(Scope::Remember(Conflicts::Replace)))
    }
}

fn assignments(preview: &Preferences) -> String {
    let mut lines = vec![
        preview.selected.describe(Role::Planner),
        preview.selected.describe(Role::Reviewer),
    ];

    // A person who never set up a pool sees the same two assignments.
    if !preview.pools().is_empty() {
        lines.push(preview.selected.describe_pool());
    }

    lines.join("\n")
}
