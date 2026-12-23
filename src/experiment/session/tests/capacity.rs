//! A reusable copy must open again. Its size is known before anyone is
//! asked for a name or a confirmation.

use super::*;
use crate::experiment::definition::{
    DEFINITION_LIMIT,
    agents::{Selection, Stored},
};

const WHY: &str = "Why is the first scan slower?";

/// A compact file with room for a context in its reusable copy.
fn crowded(lab: &Lab) -> (Brief, Selection, usize) {
    let path = lab.path("sweep/crowded.toml");

    for count in (400..).step_by(8) {
        let names: Vec<_> = (0..count).rev().map(|n| format!("a{n:04}")).collect();
        let mut text = format!(
            "version=1\nkind='question'\nquestion='{WHY}'\n[roles]\nplanner='a0000'\n\
             methodology_reviewer='a0001'\nresearch_pool='many'\n\
             [pools]\nmany={{agents={names:?},max_parallel=3}}\n[agents]\n"
        );

        for name in &names {
            text.push_str(&format!(
                "{name}={{provider='codex',model='m{name}',options={{reasoning_effort='high'}}}}\n"
            ));
        }

        fs::write(&path, &text).unwrap();
        let (brief, _, selected) = Brief::open(&path).unwrap();
        let selected = selected.unwrap();
        let size = brief.export(Some(&selected)).unwrap().len();
        assert!(
            size <= DEFINITION_LIMIT,
            "no pool leaves room for a context"
        );

        if size > DEFINITION_LIMIT - 1000 {
            return (brief, selected, size);
        }
    }

    unreachable!()
}

/// Context in two-byte letters that brings the copy to exactly `size`.
fn padding(brief: &Brief, selected: &Selection, size: usize) -> String {
    let least = brief.within(Some("x")).unwrap();
    let used = least.portable(Some(selected)).unwrap().len();
    let context = format!(
        "x{}{}",
        "é".repeat((size - used) / 2),
        "y".repeat((size - used) % 2)
    );
    let text = brief.within(Some(&context)).unwrap().export(Some(selected));
    assert_eq!(text.unwrap().len(), size);
    context
}

#[test]
fn a_copy_at_the_limit_saves_and_opens_with_every_agent() {
    for (shelf, confirm, saved) in [
        ("p", "4821", "sweep/research/full.toml"),
        ("m", "y", "home/investigations/full.toml"),
    ] {
        let lab = Lab::new();
        let (brief, selected, _) = crowded(&lab);
        let context = padding(&brief, &selected, DEFINITION_LIMIT);
        let text = lab.type_in(&[
            "/open ./crowded.toml",
            "c",
            &context,
            "",
            shelf,
            "full",
            confirm,
        ]);
        assert!(text.contains("\nSaved "), "{shelf}");
        let file = lab.path(saved);
        let bytes = fs::read_to_string(&file).unwrap();
        assert_eq!(bytes.len(), 65_536);
        assert!(text.contains(&bytes.trim_end().replace('\n', "\n  ")));

        let (copy, _, agents) = Brief::open(&file).unwrap();
        assert_eq!(copy, lab.only().brief);
        assert_eq!(copy.context(), Some(context.as_str()));
        assert_eq!(agents, Some(selected));
    }
}

#[test]
fn one_byte_over_is_refused_before_a_name_and_keeps_the_draft() {
    let lab = Lab::new();
    let (brief, selected, _) = crowded(&lab);
    let context = padding(&brief, &selected, DEFINITION_LIMIT + 1);
    let text = lab.type_in(&["/open ./crowded.toml", "c", &context, "", "p", "m", ""]);
    assert_eq!(
        text.matches("this copy would be 65537 bytes and a saved question can hold 65536. Shorten")
            .count(),
        2
    );
    assert_eq!(
        text.matches("No copy was made. Your private draft is unchanged. this")
            .count(),
        2
    );
    assert_eq!(text.matches("Save a reusable copy as well?").count(), 3);

    for absent in [
        "Name the",
        "will contain",
        "to confirm",
        "[y/N]",
        "\nSaved ",
    ] {
        assert!(!text.contains(absent), "{absent}");
    }

    assert!(!lab.path("sweep/research").exists());
    assert!(!lab.path("home/investigations").exists());

    // Drafting has its own limits. The private copy keeps everything.
    let draft = lab.only();
    assert_eq!(draft.brief.context(), Some(context.as_str()));
    let db = lab.drafts().history().unwrap().unwrap();
    assert_eq!(
        Stored::read(&db, &draft.id).unwrap().selection,
        Some(selected)
    );
}
