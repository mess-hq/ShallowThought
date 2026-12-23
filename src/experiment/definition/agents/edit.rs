//! Compare the previewed bytes before publishing a complete private file.
//! TOML edits preserve operator comments, unrelated profiles and limits.

use std::fs::File;
use std::io::Write;

use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, Item, Table, TableLike, value};

use super::{Environment, Error, Preferences, invalid};
use crate::experiment::{
    bundle::{digest, read},
    definition::DEFINITION_LIMIT,
    service::{self, HomeAccess},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::experiment) enum Conflicts {
    Refuse,
    Replace,
}

impl Preferences {
    pub fn conflicts(&self) -> Vec<String> {
        self.selected
            .agents
            .iter()
            .filter_map(|(name, selected)| {
                let existing = self.env.agents.get(name)?;
                (existing != selected)
                    .then(|| format!("{name} · {} → {}", existing.describe(), selected.describe()))
            })
            .collect()
    }

    pub(super) fn unchanged(&self) -> Result<String, Error> {
        let dir = self.file.parent().ok_or_else(cannot_edit)?;

        if service::home_at(dir, HomeAccess::Settings)?.as_deref() != Some(dir) {
            return Err(cannot_edit());
        }

        let bytes = read(&self.file, DEFINITION_LIMIT)?;

        if digest(&bytes) != self.hash {
            return Err(invalid("private environment.toml changed. Preview again"));
        }

        String::from_utf8(bytes).map_err(|_| cannot_edit())
    }

    pub fn save_defaults(&self, conflicts: Conflicts) -> Result<(), Error> {
        self.selected.validate()?;

        if conflicts == Conflicts::Refuse && !self.conflicts().is_empty() {
            return Err(invalid("confirm the conflicting profile definitions first"));
        }

        let bytes = self.render(&self.unchanged()?)?;
        let dir = self.file.parent().ok_or_else(cannot_edit)?;
        let mut staged = NamedTempFile::new_in(dir)?;
        staged.write_all(bytes.as_bytes())?;
        staged.as_file().sync_all()?;

        // An owner locks the directory for its whole life, so waiting for
        // that would never end. A writer that waited on a replaced file
        // reads the new bytes at this path and refuses.
        let lock = File::open(&self.file)?;
        lock.lock()?;
        self.unchanged()?;
        staged.persist(&self.file).map_err(|e| e.error)?;
        Ok(())
    }

    fn render(&self, original: &str) -> Result<String, Error> {
        let selected = &self.selected;
        let mut doc = original.parse::<DocumentMut>().map_err(|_| cannot_edit())?;
        let mut expected = self.env.clone();
        expected.roles = selected.roles.clone();

        for (name, profile) in &selected.agents {
            if expected.agents.get(name) == Some(profile) {
                continue;
            }

            let entry = toml::to_string(profile)
                .map_err(|_| cannot_edit())?
                .parse::<DocumentMut>()
                .map_err(|_| cannot_edit())?;
            table(&mut doc, "agents")?.insert(name, value(entry.into_table().into_inline_table()));
            expected.agents.insert(name.clone(), profile.clone());
        }

        let roles = table(&mut doc, "roles")?;
        assign(roles, "planner", selected.roles.planner.as_deref());
        assign(
            roles,
            "methodology_reviewer",
            selected.roles.methodology_reviewer.as_deref(),
        );

        let text = doc.to_string();

        if text.len() > DEFINITION_LIMIT
            || toml::from_str::<Environment>(&text).ok().as_ref() != Some(&expected)
        {
            return Err(cannot_edit());
        }

        Ok(text)
    }
}

fn assign(roles: &mut dyn TableLike, key: &str, name: Option<&str>) {
    let Some(name) = name else {
        roles.remove(key);
        return;
    };
    let mut next = toml_edit::Value::from(name);

    if let Some(old) = roles.get_mut(key).and_then(Item::as_value_mut) {
        if old.as_str() != Some(name) {
            *next.decor_mut() = old.decor().clone();
            *old = next;
        }

        return;
    }

    roles.insert(key, value(next));
}

fn table<'a>(doc: &'a mut DocumentMut, key: &str) -> Result<&'a mut dyn TableLike, Error> {
    let root = doc.as_table_mut();

    if !root.contains_key(key) {
        root.insert(key, Item::Table(Table::new()));
    }

    root.get_mut(key)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(cannot_edit)
}

fn cannot_edit() -> Error {
    invalid("cannot safely update the private environment.toml")
}
