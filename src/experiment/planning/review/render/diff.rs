//! Compare stored fields locally, even when the worker summary omits them.
//! JSON string quoting preserves whitespace and exact before/after values.

use serde_json::{Value, json};

use super::{Review, displayed};
use crate::experiment::planning::review::Revision;

impl Review {
    pub fn diff(&self, number: Option<usize>) -> String {
        let n = number.unwrap_or(self.number());

        if n == 1 {
            return "Plan v1 is the original proposal. No parent revision.".into();
        }

        let Some(after) = self.revision(n) else {
            return "No such plan revision.".into();
        };
        let Some(before) = self.revision(n - 1) else {
            return "No parent revision.".into();
        };
        let mut lines = vec![format!(
            "Local diff · v{} → v{n} · − before / + after",
            n - 1
        )];
        compare(&mut lines, "", &contents(before), &contents(after));
        lines.join("\n")
    }
}

fn contents(revision: &Revision) -> Value {
    json!({"plan": revision.plan, "researcher_corrections": revision.corrections})
}

fn compare(lines: &mut Vec<String>, path: &str, old: &Value, new: &Value) {
    if old == new {
        return;
    }

    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            // These are two instances of the same fully required schema.
            for (key, value) in a {
                let field = format!("{path}{}{key}", if path.is_empty() { "" } else { "." });
                compare(lines, &field, value, &b[key]);
            }
        }
        (Value::Array(a), Value::Array(b)) => compare_items(lines, path, a, b),
        _ => {
            line(lines, '−', path, old);
            line(lines, '+', path, new);
        }
    }
}

fn compare_items(lines: &mut Vec<String>, path: &str, old: &[Value], new: &[Value]) {
    // Keep an unchanged tail aligned across insertions and removals. The
    // new and old indices before that tail still correspond one to one.
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let a = &old[..old.len() - suffix];
    let b = &new[..new.len() - suffix];

    for i in prefix..a.len().max(b.len()) {
        let field = format!("{path}[{}]", i + 1);

        match (a.get(i), b.get(i)) {
            (Some(left), Some(right)) => compare(lines, &field, left, right),
            (Some(left), None) => line(lines, '−', &field, left),
            (None, Some(right)) => line(lines, '+', &field, right),
            _ => {}
        }
    }
}

fn line(lines: &mut Vec<String>, sign: char, path: &str, value: &Value) {
    lines.push(format!("{sign} {path} = {}", displayed(&value.to_string())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_an_inserted_or_removed_middle_item_without_rewriting_the_tail() {
        let before = json!(["one", "three"]);
        let after = json!(["one", "two", "three"]);
        let mut lines = Vec::new();
        compare(&mut lines, "hypotheses", &before, &after);
        compare(&mut lines, "hypotheses", &after, &before);
        assert_eq!(
            lines,
            [r#"+ hypotheses[2] = "two""#, r#"− hypotheses[2] = "two""#]
        );
    }
}
