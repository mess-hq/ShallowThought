//! Local preference prompts. A save returns to disclosure and cannot grant
//! a call. All choices, validation and persistence live in the library.

use std::ffi::OsStr;
use std::io::Write;
use std::sync::atomic::Ordering;

use super::{CARET, Leave, Origin, Runs, Session, Source, Step, problem};
use crate::experiment::definition::agents::{
    Conflicts, DraftSettings, Need, Preferences, Role, Scope,
};

const CANCELLED: &str = "Agent settings unchanged. No work authorized.\n";

enum Action {
    Resolve,
    Change(Role),
    Restore,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn agents(
        &mut self,
        id: &str,
        need: Need,
        edit: bool,
        unavailable: &str,
    ) -> Step<bool> {
        let Some(mut db) = self.drafts.history()? else {
            return Ok(false);
        };
        let path = crate::experiment::process::search_path();

        let mut draft = match DraftSettings::preview(&self.library.home, &db, id, need, &path) {
            Ok(p) => p,
            Err(e) => {
                self.show(&format!("{}\n", problem(unavailable, &e)))?;
                return Ok(false);
            }
        };

        let preview = &mut draft.preferences;
        let ready = need
            .roles()
            .iter()
            .all(|&role| preview.ready(role, &path).is_ok());

        if ready && !edit {
            return Ok(true);
        }

        let imported = matches!(self.drafts.load(id)?.origin, Origin::File { .. });

        let action = if edit {
            self.agent_action(preview, imported)?
        } else {
            Some(Action::Resolve)
        };

        let proceed = match action {
            Some(Action::Resolve) => true,
            Some(Action::Restore) => {
                preview.restore();
                preview.resolve_single(need, &path)?;
                true
            }
            Some(Action::Change(role)) => self.choose_profile(preview, role, &path)?,
            None => false,
        };

        if !proceed {
            self.show(CANCELLED)?;
            return Ok(ready);
        }

        for &role in need.roles() {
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

        if imported {
            prompt.push_str("\n[3] Restore from my defaults (copy once)");
        }

        prompt.push_str("\n[Enter] Cancel");
        Ok(
            match self
                .ask(&prompt, CARET)?
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "1" | "planner" => Some(Action::Change(Role::Planner)),
                "2" | "reviewer" => Some(Action::Change(Role::Reviewer)),
                "3" | "restore" if imported => Some(Action::Restore),
                _ => None,
            },
        )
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

        for (name, profile) in preview.choices(path) {
            prompt.push_str(&format!(
                "\n[{}] {name} · {}",
                names.len() + 1,
                profile.describe()
            ));
            names.push(Some(name));
        }

        if names.is_empty() {
            self.show("No eligible profiles. Check [providers] and [agents] in private environment.toml. The draft is safe.\n")?;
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
    format!(
        "{}\n{}",
        preview.selected.describe(Role::Planner),
        preview.selected.describe(Role::Reviewer)
    )
}
