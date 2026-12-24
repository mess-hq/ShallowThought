//! Remove one `key = value` row and leave its neighbours' text alone. The
//! table that writes a row can be further out than the one that holds its
//! key, as in `careful.cost = 'low'`, so a search starts at the top.

use toml_edit::{Decor, InlineTable, Item, Key, RawString, Table, TableLike, Value};

type Path = Vec<String>;

/// Remove a row, or a table that has none, with the comments directly
/// above and beside it. A comment set apart by a blank line stays.
pub(super) fn remove(item: &mut Item, path: &[&str]) {
    let written = match item {
        Item::Table(table) => cut_headed(table, path),
        Item::Value(Value::InlineTable(table)) => cut_inline(table, path),
        _ => return,
    };

    if written {
        return;
    }

    let (Some(table), Some((key, rest))) = (item.as_table_like_mut(), path.split_first()) else {
        return;
    };

    if rest.is_empty() {
        table.remove(key);
    } else if let Some(item) = table.get_mut(key) {
        remove(item, rest);
    }
}

/// Whether a comment would go with an emptied table that none of its own
/// keys had.
pub(super) fn commented(top: &Item, path: &[&str]) -> bool {
    let item = path.iter().try_fold(top, |item, key| item.get(key));

    let inside = match item {
        Some(Item::Table(table)) => around(table.decor()),
        Some(Item::Value(Value::InlineTable(table))) => noted(&text(Some(table.trailing()), "")),
        _ => false,
    };

    inside || beside(top, path)
}

fn beside(item: &Item, path: &[&str]) -> bool {
    let own = match item {
        Item::Table(table) => headed_comment(table, path),
        Item::Value(Value::InlineTable(table)) => Gap::find(table, path).map(|gap| gap.owned()),
        _ => None,
    };

    own.unwrap_or_else(|| {
        let Some((key, rest)) = path.split_first() else {
            return false;
        };
        item.get(key).is_some_and(|item| beside(item, rest))
    })
}

fn headed_comment(table: &Table, path: &[&str]) -> Option<bool> {
    let rows = table.get_values();
    let (keys, value) = &rows[position(&rows, path)?];
    let lead = lead(keys, "");
    let suffix = text(value.decor().suffix(), "");
    Some(noted(&lead[apart(&lead).len()..]) || noted(&suffix))
}

/// Under a header each row owns its line. Only a note set apart above it
/// needs another place: the next row, the previous one or the header.
fn cut_headed(table: &mut Table, path: &[&str]) -> bool {
    let rows = table.get_values();
    let Some(at) = position(&rows, path) else {
        return false;
    };
    let (keys, value) = &rows[at];
    let mut note = apart(&lead(keys, "")).to_owned();

    // The last row also holds a note that an earlier removal left below it.
    if let Some((_, below)) = text(value.decor().suffix(), "").split_once('\n') {
        note = format!("{note}{below}\n");
    }

    let next = rows.get(at + 1).map(|(keys, _)| names(keys));
    let previous = at.checked_sub(1).map(|at| names(&rows[at].0));
    take(table, path);

    if note.is_empty() {
        return true;
    }

    if let Some(next) = next {
        prefix(table, &next, |own| note + own);
        return true;
    }

    let value = previous.and_then(|path| {
        let (key, parent) = parent(table, &path)?;
        parent.get_mut(key)?.as_value_mut()
    });

    let decor = match value {
        Some(value) => value.decor_mut(),
        None => table.decor_mut(),
    };

    let suffix = text(decor.suffix(), "");
    // End with a blank line, so that a row added later does not adopt it.
    decor.set_suffix(format!("{suffix}\n{}\n", note.trim_end()));
    true
}

fn cut_inline(table: &mut InlineTable, path: &[&str]) -> bool {
    let Some(gap) = Gap::find(table, path) else {
        return false;
    };
    let text = gap.closed();
    take(table, path);

    match gap.next {
        Some(next) => prefix(table, &next, |_| text),
        None if table.is_empty() && text.trim().is_empty() => table.set_trailing(""),
        None => table.set_trailing(text),
    }

    true
}

/// The text on either side of one row of an inline table. After a comma the
/// parser files the rest of the line under the next key, so a plain removal
/// would take the previous line's comment and leave the row's own behind.
struct Gap {
    before: String,
    after: String,
    next: Option<Path>,
}

impl Gap {
    fn find(table: &InlineTable, path: &[&str]) -> Option<Self> {
        let rows = table.get_values();
        let at = position(&rows, path)?;
        let next = rows.get(at + 1);

        Some(Self {
            before: lead(&rows[at].0, " "),
            after: next.map_or_else(|| tail(table, rows[at].1), |(keys, _)| lead(keys, " ")),
            next: next.map(|(keys, _)| names(keys)),
        })
    }

    /// What stays between the neighbours once the row is gone.
    fn closed(&self) -> String {
        // It shares the line with an earlier key, so that line stays whole.
        let Some((previous, above)) = self.before.split_once('\n') else {
            return self.after.clone();
        };
        let note = apart(above);

        match self.after.split_once('\n') {
            Some((_, below)) => format!("{previous}\n{note}{below}"),
            // The next key moves up to the start of the same line.
            None if self.next.is_some() => self.before.clone(),
            None if noted(previous) || !note.is_empty() => {
                format!("{previous}\n{note}{}", self.after)
            }
            None => self.after.clone(),
        }
    }

    /// Whether the row itself has a comment above or beside it.
    fn owned(&self) -> bool {
        self.before.split_once('\n').is_some_and(|(_, above)| {
            let beside = self.after.split('\n').next();
            noted(&above[apart(above).len()..]) || beside.is_some_and(noted)
        })
    }
}

/// The start of a key's leading text, up to the last blank line. Empty
/// unless it holds a comment.
fn apart(lead: &str) -> &str {
    let mut end = 0;
    let mut length = 0;

    for line in lead.split_inclusive('\n') {
        length += line.len();

        if line.ends_with('\n') && line.trim().is_empty() {
            end = length;
        }
    }

    let note = &lead[..end];
    if noted(note) { note } else { "" }
}

fn noted(text: &str) -> bool {
    text.contains('#')
}

fn around(decor: &Decor) -> bool {
    [decor.prefix(), decor.suffix()]
        .into_iter()
        .any(|raw| noted(&text(raw, "")))
}

fn position(rows: &[(Vec<&Key>, &Value)], path: &[&str]) -> Option<usize> {
    rows.iter()
        .position(|(keys, _)| keys.iter().map(|key| key.get()).eq(path.iter().copied()))
}

fn names(keys: &[&Key]) -> Path {
    keys.iter().map(|key| key.get().to_owned()).collect()
}

fn take(table: &mut dyn TableLike, path: &[&str]) {
    if let Some((key, table)) = parent(table, path) {
        table.remove(key);
    }
}

/// Rewrite the text in front of one row.
fn prefix(table: &mut dyn TableLike, path: &[String], change: impl FnOnce(&str) -> String) {
    let Some((name, table)) = parent(table, path) else {
        return;
    };

    if let Some(mut key) = table.key_mut(name) {
        let own = text(key.leaf_decor().prefix(), "");
        key.leaf_decor_mut().set_prefix(change(&own));
    }
}

/// The last key of a path and the table that holds it.
fn parent<'a, 'p, S: AsRef<str>>(
    table: &'a mut dyn TableLike,
    path: &'p [S],
) -> Option<(&'p str, &'a mut dyn TableLike)> {
    let (key, parents) = path.split_last()?;
    let mut table = table;

    for name in parents {
        table = table.get_mut(name.as_ref())?.as_table_like_mut()?;
    }

    Some((key.as_ref(), table))
}

fn lead(keys: &[&Key], usual: &str) -> String {
    let prefix = keys.last().and_then(|key| key.leaf_decor().prefix());
    text(prefix, usual)
}

/// Without a last comma, the value itself keeps what follows it.
fn tail(table: &InlineTable, last: &Value) -> String {
    let usual = if table.trailing_comma() { "" } else { " " };
    text(last.decor().suffix(), usual) + &text(Some(table.trailing()), "")
}

fn text(raw: Option<&RawString>, usual: &str) -> String {
    raw.and_then(RawString::as_str).unwrap_or(usual).to_owned()
}
