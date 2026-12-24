//! Turn a changed environment into edits of the text a person wrote. Only
//! what differs is touched, so comments, order and other entries stay.

mod inline;

use std::path::Path;

use clap::ValueEnum;
use toml_edit::{
    Array, Decor, DocumentMut, InlineTable, Item, RawString, Table, TableLike, Value, value,
};

use super::{Cost, Environment, Error, Listed, Pool, Preferences, file::cannot_edit, invalid};
use crate::experiment::{
    definition::DEFINITION_LIMIT,
    worker::{Installation, Provider},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::experiment) enum Conflicts {
    Refuse,
    Replace,
}

impl Preferences {
    pub fn conflicts(&self) -> Vec<String> {
        let agents = self.selected.agents.iter().filter_map(|(name, selected)| {
            let existing = self.env.profile(name)?;
            (existing != selected)
                .then(|| format!("{name} · {} → {}", existing.describe(), selected.describe()))
        });
        let pools = self.selected.pools.iter().filter_map(|(name, selected)| {
            let existing = self.env.pools.get(name)?;
            (existing != selected).then(|| {
                format!(
                    "pool {name} · {} → {}",
                    existing.describe(),
                    selected.describe()
                )
            })
        });
        agents.chain(pools).collect()
    }

    pub fn save_defaults(&self, conflicts: Conflicts) -> Result<(), Error> {
        self.selected.validate()?;

        if conflicts == Conflicts::Refuse && !self.conflicts().is_empty() {
            return Err(invalid("confirm the conflicting profile definitions first"));
        }

        let text = self.original.text()?;
        let text = rewrite(&text, &self.env, &self.remembered(), self.original.file())?;
        self.original.publish(&text)?;
        Ok(())
    }

    fn remembered(&self) -> Environment {
        let selected = &self.selected;
        let mut next = self.env.clone();
        next.roles = selected.roles.clone();

        // Selection resolves inherited defaults to names. Remembering those
        // names must not pin a planner that follows the campaign worker.
        if selected.roles.planner.as_deref() == self.env.planner() {
            next.roles.planner.clone_from(&self.env.roles.planner);
        }

        // A draft without a pool says nothing about the operator's preference.
        if selected.roles.research_pool.is_none()
            || selected.roles.research_pool.as_deref() == self.env.research_pool()
        {
            next.roles.research_pool = self.env.roles.research_pool.clone();
        }

        // A rating and note describe the assignment they were written for.
        // A replacement starts unrated.
        for (name, profile) in &selected.agents {
            if next.profile(name) != Some(profile) {
                next.agents.insert(name.clone(), profile.clone().into());
            }
        }

        next.pools.extend(selected.pools.clone());
        next
    }
}

/// The text to publish. Reading it back must give exactly `after`.
pub(super) fn rewrite(
    original: &str,
    before: &Environment,
    after: &Environment,
    file: &Path,
) -> Result<String, Error> {
    // Replacing a profile can also change a pool that was not chosen.
    after.check(file)?;

    if before == after {
        return Ok(original.to_owned());
    }

    let mut doc = original.parse::<DocumentMut>().map_err(|_| cannot_edit())?;

    if after.max_elapsed_seconds != before.max_elapsed_seconds {
        let seconds = after
            .max_elapsed_seconds
            .map(i64::try_from)
            .transpose()
            .map_err(|_| cannot_edit())?;
        assign(doc.as_table_mut(), "max_elapsed_seconds", seconds);
    }

    for (provider, cli) in &after.providers {
        if before.providers.get(provider) != Some(cli) {
            install(entry(&mut doc, "providers", provider.info().name)?, cli);
        }
    }

    for (name, listed) in &after.agents {
        let old = before.agents.get(name);

        if old != Some(listed) {
            list(entry(&mut doc, "agents", name)?, old, listed)?;
        }
    }

    for (name, pool) in &after.pools {
        if before.pools.get(name) != Some(pool) {
            gather(entry(&mut doc, "pools", name)?, pool);
        }
    }

    if after.roles != before.roles {
        let roles = table(&mut doc, "roles")?;
        assign(roles, "planner", after.roles.planner.as_deref());
        assign(
            roles,
            "methodology_reviewer",
            after.roles.methodology_reviewer.as_deref(),
        );
        assign(roles, "research_pool", after.roles.research_pool.as_deref());
    }

    let text = doc.to_string();

    if text.len() > DEFINITION_LIMIT {
        return Err(invalid(format!(
            "these settings would take {} bytes. The limit is {DEFINITION_LIMIT}. Shorten a note or remove an unused entry",
            text.len()
        )));
    }

    if toml::from_str::<Environment>(&text).ok().as_ref() != Some(after) {
        return Err(cannot_edit());
    }

    Ok(text)
}

fn install(entry: &mut dyn Fields, cli: &Installation) {
    assign(entry, "executable", Some(cli.executable.as_str()));
    assign(entry, "cli_version", Some(cli.cli_version.as_str()));
    assign(entry, "sandbox", cli.sandbox.as_deref());
}

fn list(entry: &mut dyn Fields, old: Option<&Listed>, listed: &Listed) -> Result<(), Error> {
    let Listed { profile, note } = listed;
    assign(entry, "provider", Some(profile.provider.info().name));
    assign(entry, "model", Some(profile.model.as_str()));

    // A replacement can change the provider, so compare every known key.
    let settings = Provider::value_variants()
        .iter()
        .flat_map(|provider| provider.info().options);
    let options = settings.map(|setting| {
        let before = old.and_then(|l| (setting.get)(&l.profile.options));
        (setting.key, before, (setting.get)(&profile.options))
    });
    choose(entry, options)?;

    if old.map_or(Cost::Unknown, |l| l.note.cost) != note.cost {
        let cost = (note.cost != Cost::Unknown).then(|| note.cost.name());
        assign(entry, "cost", cost);
    }

    assign(entry, "description", note.description.as_deref());
    Ok(())
}

/// Change only the options that differ, each given as its key with the old
/// and the new value. Explicit defaults, siblings and their comments stay.
fn choose<'a>(
    entry: &mut dyn Fields,
    options: impl Iterator<Item = (&'a str, Option<&'a str>, Option<&'a str>)>,
) -> Result<(), Error> {
    let changed: Vec<_> = options.filter(|(_, old, new)| old != new).collect();

    if changed.is_empty() {
        return Ok(());
    }

    for (key, _, new) in changed {
        if new.is_some() {
            let table = child(entry, "options", || value(InlineTable::new()))?;
            assign(table, key, new);
        } else {
            remove(entry, &["options", key]);
        }
    }

    let options = entry.get("options").and_then(Item::as_table_like);

    if options.is_some_and(TableLike::is_empty) && !commented(entry, "options") {
        remove(entry, &["options"]);
    }

    Ok(())
}

/// Whether an emptied entry has a comment that none of its keys owned.
fn commented(parent: &mut dyn Fields, key: &str) -> bool {
    // Text that cannot be read back might be one.
    let noted = |text: &RawString| text.as_str().is_none_or(|text| text.contains('#'));

    let around = |decor: &Decor| {
        [decor.prefix(), decor.suffix()]
            .into_iter()
            .flatten()
            .any(noted)
    };

    let inside = match parent.get(key) {
        Some(Item::Table(table)) => around(table.decor()),
        Some(Item::Value(Value::InlineTable(table))) => noted(table.trailing()),
        _ => false,
    };

    if let Some(parent) = parent.inline() {
        return inside || inline::commented(parent, key);
    }

    let value = parent.get(key).and_then(Item::as_value);
    inside
        || value.is_some_and(|value| around(value.decor()))
        || parent.key(key).is_some_and(|key| around(key.leaf_decor()))
}

/// Remove one key, with the comments directly above and beside it only.
fn remove(table: &mut dyn Fields, path: &[&str]) {
    if table
        .inline()
        .is_some_and(|table| inline::remove(table, path))
    {
        return;
    }

    match path {
        [] => {}
        [key] => {
            table.remove(key);
        }
        [key, rest @ ..] => {
            if let Some(table) = table.get_mut(key).and_then(fields) {
                remove(table, rest);
            }
        }
    }
}

fn gather(entry: &mut dyn Fields, pool: &Pool) {
    let agents: Array = pool.agents.iter().map(String::as_str).collect();
    assign(entry, "agents", Some(agents));
    assign(entry, "max_parallel", Some(i64::from(pool.max_parallel)));
}

/// Set one key, or drop it. An equal value keeps its own spelling.
fn assign(table: &mut dyn Fields, key: &str, next: Option<impl Into<Value>>) {
    let Some(next) = next else {
        return remove(table, &[key]);
    };
    let mut next = next.into();

    let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) else {
        table.insert(key, value(next));
        return;
    };

    if !same(old, &next) {
        *next.decor_mut() = old.decor().clone();
        *old = next;
    }
}

fn same(old: &Value, next: &Value) -> bool {
    match (old, next) {
        (Value::Array(old), Value::Array(next)) => {
            old.len() == next.len() && old.iter().zip(next).all(|(old, next)| same(old, next))
        }
        _ => {
            (old.as_str().is_some() && old.as_str() == next.as_str())
                || (old.as_integer().is_some() && old.as_integer() == next.as_integer())
        }
    }
}

/// One named entry. A new one follows the style of its neighbours.
fn entry<'a>(doc: &'a mut DocumentMut, key: &str, name: &str) -> Result<&'a mut dyn Fields, Error> {
    let parent = table(doc, key)?;
    let headed = parent.iter().any(|(_, item)| item.is_table());

    child(parent, name, || {
        if headed {
            section()
        } else {
            value(InlineTable::new())
        }
    })
}

fn table<'a>(doc: &'a mut DocumentMut, key: &str) -> Result<&'a mut dyn Fields, Error> {
    child(doc.as_table_mut(), key, section)
}

fn section() -> Item {
    let mut table = Table::new();
    table.decor_mut().set_prefix("\n");
    Item::Table(table)
}

fn child<'a>(
    parent: &'a mut dyn Fields,
    key: &str,
    new: impl FnOnce() -> Item,
) -> Result<&'a mut dyn Fields, Error> {
    if !parent.contains_key(key) {
        parent.insert(key, new());
    }

    parent.get_mut(key).and_then(fields).ok_or_else(cannot_edit)
}

/// Either way of writing a table. An inline one needs more care, because
/// it keeps comments between its keys.
trait Fields: TableLike {
    fn inline(&mut self) -> Option<&mut InlineTable>;
}

impl Fields for Table {
    fn inline(&mut self) -> Option<&mut InlineTable> {
        None
    }
}

impl Fields for InlineTable {
    fn inline(&mut self) -> Option<&mut InlineTable> {
        Some(self)
    }
}

fn fields(item: &mut Item) -> Option<&mut dyn Fields> {
    match item {
        Item::Table(table) => Some(table),
        Item::Value(Value::InlineTable(table)) => Some(table),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
