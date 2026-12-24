//! Remove a key from an inline table. After a comma the parser files the
//! rest of that line under the next key, so a plain removal would take the
//! previous line's comment and leave the removed line's own one behind.

use toml_edit::{InlineTable, Item, Key, RawString, TableLike, Value};

/// The text on either side of one `key = value` row.
struct Row {
    before: String,
    after: String,
    next: Option<Vec<String>>,
}

impl Row {
    fn find(table: &InlineTable, path: &[&str]) -> Option<Self> {
        let rows = table.get_values();
        let at = rows
            .iter()
            .position(|(keys, _)| keys.iter().map(|key| key.get()).eq(path.iter().copied()))?;
        let next = rows.get(at + 1);

        Some(Self {
            before: lead(&rows[at].0),
            after: next.map_or_else(|| tail(table, rows[at].1), |(keys, _)| lead(keys)),
            next: next.map(|(keys, _)| keys.iter().map(|key| key.get().to_owned()).collect()),
        })
    }

    /// What stays between the neighbours once this row is gone.
    fn joined(&self) -> String {
        // It shares the line with an earlier key, so that line stays whole.
        let Some((previous, _)) = self.before.split_once('\n') else {
            return self.after.clone();
        };

        match self.after.split_once('\n') {
            Some((_, below)) => format!("{previous}\n{below}"),
            // The next key moves up to the start of the same line.
            None if self.next.is_some() => self.before.clone(),
            None if previous.contains('#') => format!("{previous}\n{}", self.after),
            None => self.after.clone(),
        }
    }

    fn commented(&self) -> bool {
        self.before.split_once('\n').is_some_and(|(_, above)| {
            let beside = self.after.split('\n').next();
            above.contains('#') || beside.is_some_and(|text| text.contains('#'))
        })
    }
}

/// Remove one row with the comments directly above and beside it. False if
/// this table does not write the row itself.
pub(super) fn remove(table: &mut InlineTable, path: &[&str]) -> bool {
    let (Some(row), Some((key, parents))) = (Row::find(table, path), path.split_last()) else {
        return false;
    };
    let text = row.joined();

    if let Some(parent) = descend(table, parents.iter().copied()) {
        parent.remove(key);
    }

    match row.next.as_deref().and_then(<[_]>::split_last) {
        Some((key, parents)) => {
            let parent = descend(table, parents.iter().map(String::as_str));

            if let Some(mut key) = parent.and_then(|parent| parent.key_mut(key)) {
                key.leaf_decor_mut().set_prefix(text);
            }
        }
        None if table.is_empty() && text.trim().is_empty() => table.set_trailing(""),
        None => table.set_trailing(text),
    }

    true
}

/// Whether a comment above or beside one row would go with it.
pub(super) fn commented(table: &InlineTable, key: &str) -> bool {
    Row::find(table, &[key]).is_some_and(|row| row.commented())
}

fn descend<'a, 'b>(
    table: &'a mut InlineTable,
    path: impl Iterator<Item = &'b str>,
) -> Option<&'a mut dyn TableLike> {
    let mut table: &mut dyn TableLike = table;

    for key in path {
        table = table.get_mut(key).and_then(Item::as_table_like_mut)?;
    }

    Some(table)
}

fn lead(keys: &[&Key]) -> String {
    let prefix = keys.last().and_then(|key| key.leaf_decor().prefix());
    text(prefix, " ")
}

/// Without a last comma, the value itself keeps what follows it.
fn tail(table: &InlineTable, last: &Value) -> String {
    let usual = if table.trailing_comma() { "" } else { " " };
    text(last.decor().suffix(), usual) + &text(Some(table.trailing()), "")
}

fn text(raw: Option<&RawString>, usual: &str) -> String {
    raw.and_then(RawString::as_str).unwrap_or(usual).to_owned()
}
