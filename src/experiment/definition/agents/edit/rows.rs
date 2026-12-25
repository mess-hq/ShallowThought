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
    Some(noted(&lead[apart(&lead).len()..]) || noted(&suffix(value)))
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
    if let Some((_, below)) = suffix(value).split_once('\n') {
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
    settle(table, path);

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

/// A row added in the same save has no leading text yet, and the end of the
/// line above it still follows it. Before that line goes, put its end back
/// and start a line for the new row. A line that written rows share stays.
fn settle(table: &mut InlineTable, path: &[&str]) -> Option<()> {
    let rows = table.get_values();
    let at = position(&rows, path)?;
    let (keys, value) = &rows[at];
    let above = lead(keys, "");
    let (_, indent) = above.rsplit_once('\n')?;

    // Without a last comma, the end of the line is still beside the value.
    if suffix(value).contains('\n') {
        return None;
    }

    let (added, _) = rows.get(at + 1).filter(|(keys, _)| fresh(keys))?;
    let written = rows[at + 1..].iter().find(|(keys, _)| !fresh(keys));

    let after = match written {
        Some((keys, _)) => lead(keys, ""),
        None => text(Some(table.trailing()), ""),
    };

    let (line, below) = match after.split_once('\n') {
        Some((line, below)) => (line, format!("\n{below}")),
        None if written.is_some() => return None,
        None => ("", after.clone()),
    };

    let start = format!("{line}\n{indent}");
    let added = names(added);
    let written = written.map(|(keys, _)| names(keys));
    prefix(table, &added, |_| start);

    match written {
        Some(written) => prefix(table, &written, |_| below),
        None => table.set_trailing(below),
    }

    Some(())
}

/// The text on either side of one row of an inline table. After a comma the
/// parser files the rest of the line under the next key, so a plain removal
/// would take the previous line's comment and leave the row's own behind.
struct Gap {
    /// The rest of the line above. Empty if a comma starts this one. None if
    /// what follows the row can belong to an earlier key: they share a line,
    /// or a comma starts this one and a last comma ends the table.
    start: Option<String>,
    above: String,
    after: String,
    next: Option<Path>,
}

impl Gap {
    fn find(table: &InlineTable, path: &[&str]) -> Option<Self> {
        let rows = table.get_values();
        let at = position(&rows, path)?;
        let (keys, value) = &rows[at];
        let next = rows.get(at + 1);
        let before = lead(keys, " ");

        let (start, above) = match before.split_once('\n') {
            Some((line, above)) => (Some(format!("{line}\n")), above),
            None => {
                // A line can also end ahead of the comma that starts this one.
                let previous = at.checked_sub(1).map(|at| suffix(rows[at].1));
                let ended = previous.is_some_and(|text| text.contains('\n'));
                // What follows a last comma can be older than this row.
                let own = next.is_some() || !table.trailing_comma();
                ((ended && own).then(String::new), before.as_str())
            }
        };

        Some(Self {
            after: next.map_or_else(
                || tail(table, value),
                |(keys, _)| between(value, above, &lead(keys, " ")),
            ),
            next: next.map(|(keys, _)| names(keys)),
            above: above.to_owned(),
            start,
        })
    }

    /// What stays between the neighbours once the row is gone.
    fn closed(&self) -> String {
        // What follows can belong to an earlier key, so it stays whole.
        let Some(start) = &self.start else {
            return self.after.clone();
        };
        let note = apart(&self.above);

        match self.after.split_once('\n') {
            // At most a comma is left on that line. A note moved up beside it
            // would pass for a comment on a row added there later.
            Some((_, below)) if start.is_empty() && noted(below) => format!("\n{below}"),
            Some((_, below)) => format!("{start}{note}{below}"),
            // The next key moves up to the start of the same line.
            None if self.next.is_some() => format!("{start}{}", self.above),
            None if noted(start) || !note.is_empty() => format!("{start}{note}{}", self.after),
            None => self.after.clone(),
        }
    }

    /// Whether the row itself has a comment above or beside it.
    fn owned(&self) -> bool {
        let beside = self.after.split('\n').next();
        let above = &self.above[apart(&self.above).len()..];
        self.start.is_some() && (noted(above) || beside.is_some_and(noted))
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

/// Whether the row was added since the file was read.
fn fresh(keys: &[&Key]) -> bool {
    keys.last()
        .is_some_and(|key| key.leaf_decor().prefix().is_none())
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
        let next = change(&own);

        // The usual space is no text of its own, so an added row stays fresh.
        if key.leaf_decor().prefix().is_some() || next != " " {
            key.leaf_decor_mut().set_prefix(next);
        }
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

/// The text from a value to the next key, as it should read without the row
/// and its comma. A row added below a last line without a comma leaves the
/// end of that line ahead of its own.
fn between(value: &Value, above: &str, lead: &str) -> String {
    let own = suffix(value);

    let Some((_, below)) = own.split_once('\n') else {
        return lead.to_owned();
    };

    // If the next key followed the comma, it now starts the line, like the
    // old row did.
    let rest = if lead.contains('\n') {
        lead
    } else {
        above.rsplit('\n').next().unwrap_or(lead)
    };

    if noted(below) {
        // Set it apart, so that the next key does not adopt it.
        let rest = rest.strip_prefix('\n').unwrap_or(rest);
        format!("{}\n\n{rest}", own.trim_end())
    } else {
        format!("{}{rest}", own.trim_end_matches([' ', '\t']))
    }
}

/// Without a last comma, the value itself keeps what follows it.
fn tail(table: &InlineTable, last: &Value) -> String {
    let usual = if table.trailing_comma() { "" } else { " " };
    text(last.decor().suffix(), usual) + &text(Some(table.trailing()), "")
}

fn suffix(value: &Value) -> String {
    text(value.decor().suffix(), "")
}

fn text(raw: Option<&RawString>, usual: &str) -> String {
    raw.and_then(RawString::as_str).unwrap_or(usual).to_owned()
}
