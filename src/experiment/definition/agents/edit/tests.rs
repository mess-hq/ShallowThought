//! Options at the editor's own boundary. No provider has two of them yet,
//! so these keys belong to the test and never enter a profile.

use super::*;

type Change<'a> = (&'a str, Option<&'a str>, Option<&'a str>);

const INLINE: &str = "# mine\n[agents]\nsol = { model = 'm', options = { first = 'one', \
                      second = 'two' } } # daily\n";
const COMMENTED: &str = "[agents.sol]\nmodel = 'm' # exact\n# why\n\
                         options = { first = 'one', second = 'two' } # chosen\n";
const HEADED: &str = "[agents.sol]\nmodel = 'm' # exact\n\n# why\n[agents.sol.options] # chosen\n\
                      # about first\nfirst = 'one' # beside first\n# about second\nsecond = 'two' # beside second\n\n\
                      [roles] # next\nplanner = 'sol'\n";
const DOTTED: &str = "[agents.sol]\nmodel = 'm' # exact\noptions.first = 'one' # beside first\n\
                      options.second = 'two' # beside second\n";
const SPREAD: &str = "[agents.sol]\noptions = {\n  # about first\n  first = 'one', # beside first\n  \
                      # about second\n  second = 'two', # beside second\n}\n";
const NO_LAST_COMMA: &str = "[agents.sol]\noptions = { # mine\n  first = 'one', # beside first\n  \
                             second = 'two' # beside second\n}\n";
const NESTED: &str = "[agents]\nsol = {\n  model = 'm', # exact\n  # why\n  options = {\n    \
                      first = 'one', # beside first\n    second = 'two', # beside second\n    # last\n  \
                      }, # chosen\n  cost = 'low', # paid\n} # daily\n";
const NESTED_DOTTED: &str = "[agents]\nsol = {\n  model = 'm', # exact\n  \
                             options.first = 'one', # beside first\n  \
                             options.second = 'two', # beside second\n  cost = 'low', # paid\n}\n";
const ALL_DOTTED: &str = "agents = {\n  sol.model = 'm', # exact\n  sol.options.first = 'one', # beside first\n  \
                          sol.options.second = 'two', # beside second\n  luna.model = 'n', # paid\n}\n";
const DOTTED_ENTRY: &str = "agents = {\n  sol.model = 'm', # exact\n  \
                            sol.options = { first = 'one', second = 'two' }, # chosen\n  \
                            luna.model = 'n', # paid\n}\n";
const COMMA_FIRST: &str = "[agents]\nsol = {\n  model = 'm' # exact\n, \
                           options = { first = 'one', second = 'two' } # chosen\n, cost = 'low' # paid\n}\n";
const LAYOUTS: [&str; 11] = [
    INLINE,
    COMMENTED,
    HEADED,
    DOTTED,
    SPREAD,
    NO_LAST_COMMA,
    NESTED,
    NESTED_DOTTED,
    ALL_DOTTED,
    DOTTED_ENTRY,
    COMMA_FIRST,
];

const FIRST: Change = ("first", Some("one"), None);
const SECOND: Change = ("second", Some("two"), None);

fn edit(text: &str, changes: &[Change]) -> String {
    let mut doc: DocumentMut = text.parse().unwrap();
    let mut sol = entry(&mut doc, "agents", "sol").unwrap();
    choose(&mut sol, changes.iter().copied()).unwrap();
    doc.to_string()
}

fn options(text: &str) -> Option<toml::Table> {
    let doc: toml::Table = toml::from_str(text).unwrap();
    let options = doc["agents"]["sol"].get("options")?;
    Some(options.as_table().unwrap().clone())
}

fn keep<'a>(change: &Change<'a>) -> Change<'a> {
    (change.0, change.1, change.1)
}

#[test]
fn clearing_either_option_preserves_the_other_and_every_unrelated_comment() {
    for text in LAYOUTS {
        assert_eq!(edit(text, &[keep(&FIRST), keep(&SECOND)]), text);

        clears(text, FIRST, SECOND);
        clears(text, SECOND, FIRST);
    }
}

fn clears(text: &str, cleared: Change, kept: Change) {
    let next = edit(text, &[cleared, keep(&kept)]);
    let left = options(&next).unwrap();
    assert_eq!(left.len(), 1, "{next}");
    assert_eq!(left[kept.0].as_str(), kept.1, "{next}");

    // The quotes prove that nothing rewrote the remaining value.
    let written = format!("{} = '{}'", kept.0, kept.1.unwrap());
    assert!(next.contains(&written), "{next}");

    for (_, comment) in text.lines().filter_map(|line| line.split_once('#')) {
        let own = comment.ends_with(cleared.0);
        assert_eq!(next.contains(comment), !own, "{comment}\n{next}");
    }

    // Each comment also stays on its own line. Only a last comma can go.
    let lines = |text: &str| -> Vec<_> { text.lines().map(|l| l.replace(',', "")).collect() };
    let left = lines(&next);

    for line in lines(text).iter().filter(|line| !line.contains(cleared.0)) {
        assert!(left.contains(line), "{line}\n{next}");
    }
}

#[test]
fn an_option_is_set_in_place_and_an_absent_one_joins_the_same_table() {
    for text in LAYOUTS {
        let changed = ("second", Some("two"), Some("2"));
        let next = edit(text, &[keep(&FIRST), changed]);
        assert_eq!(next, text.replace("'two'", "\"2\""));

        let next = edit(
            text,
            &[keep(&FIRST), keep(&SECOND), ("third", None, Some("3"))],
        );
        let all = options(&next).unwrap();
        assert_eq!(all.len(), 3, "{next}");
        assert_eq!(all["third"].as_str(), Some("3"));
        assert!(next.contains("first = 'one'") && next.contains("second = 'two'"));
    }

    let next = edit("[agents.sol]\nmodel = 'm'\n", &[("third", None, Some("3"))]);
    assert_eq!(options(&next).unwrap()["third"].as_str(), Some("3"));
}

/// An added row lands between the last comma and the text after it, or ahead
/// of the next entry's row. That text can belong to a row that then goes.
#[test]
fn an_added_option_never_adopts_the_comments_of_one_that_goes() {
    let third = ("third", None, Some("3"));

    for text in LAYOUTS {
        for changes in [[keep(&FIRST), third, SECOND], [third, FIRST, SECOND]] {
            let next = edit(text, &changes);
            let left: Vec<_> = changes
                .iter()
                .filter_map(|(key, _, new)| Some((*key, (*new)?)))
                .collect();
            let all = options(&next).unwrap();
            let all: Vec<_> = all
                .iter()
                .map(|(k, v)| (&**k, v.as_str().unwrap()))
                .collect();
            assert_eq!(all, left, "{next}");

            for (_, comment) in text.lines().filter_map(|line| line.split_once('#')) {
                let gone = changes
                    .iter()
                    .any(|(key, _, new)| new.is_none() && comment.ends_with(key));
                assert_eq!(
                    next.matches(comment).count(),
                    usize::from(!gone),
                    "{comment}\n{next}"
                );
            }
        }
    }
}

/// A blank line sets a note apart, so it is about more than the next key.
#[test]
fn a_note_set_apart_by_a_blank_line_outlives_the_key_below_it() {
    for (start, end, indent) in [
        ("[agents.sol.options]\n", "\n[roles]\nplanner = 'sol'\n", ""),
        (
            "[agents.sol]\nmodel = 'm' # exact\n",
            "\n[roles]\n",
            "options.",
        ),
        ("[agents.sol]\n", "cost = 'low'\n", "options."),
        ("[agents.sol]\noptions = {\n", "}\n", "  "),
        (
            "[agents]\nsol = {\n  model = 'm',\n",
            "  cost = 'low',\n}\n",
            "  options.",
        ),
    ] {
        let comma = if start.contains('{') { "," } else { "" };

        let row = |key: &str, value: &str| {
            format!("\n  # note on {key}\n\n  # about {key}\n{indent}{key} = '{value}'{comma}\n")
        };

        let text = [start, &row("first", "one"), &row("second", "two"), end].concat();

        for changes in [
            &[FIRST, keep(&SECOND)][..],
            &[keep(&FIRST), SECOND],
            &[FIRST, SECOND],
            // The first note moves below second, which goes next.
            &[SECOND, FIRST],
        ] {
            let next = edit(&text, changes);

            for (key, _, new) in changes {
                assert_eq!(
                    next.matches(&format!("# note on {key}\n")).count(),
                    1,
                    "{next}"
                );
                assert_eq!(
                    next.contains(&format!("# about {key}\n")),
                    new.is_some(),
                    "{next}"
                );
            }

            // Reading and writing it again moves nothing.
            assert_eq!(edit(&next, &[]), next);
            assert_eq!(next.contains(" # exact\n"), text.contains(" # exact\n"));
        }
    }
}

/// Text on one line is shared, so removing a key never moves it.
#[test]
fn removing_a_key_keeps_the_spacing_of_its_neighbours() {
    for (text, key, expected) in [
        ("{ a = 1, b = 2 }", "a", "{ b = 2 }"),
        ("{ a = 1, b = 2 }", "b", "{ a = 1 }"),
        ("{a = 1, b = 2}", "b", "{a = 1}"),
        ("{\n  a = 1, b = 2, # both\n}", "a", "{\n  b = 2, # both\n}"),
        ("{\n  a = 1, b = 2, # both\n}", "b", "{\n  a = 1, # both\n}"),
        ("{\n  a = 1, # one\n  b = 2 }", "b", "{\n  a = 1 # one\n }"),
        (
            "{\n  # note\n\n  a = 1,\n  b = 2,\n}",
            "b",
            "{\n  # note\n\n  a = 1,\n}",
        ),
    ] {
        let mut doc: DocumentMut = format!("t = {text}\n").parse().unwrap();
        table(&mut doc, "t").unwrap().remove(key);
        assert_eq!(doc.to_string(), format!("t = {expected}\n"));
    }
}

/// A row added below a last line without a comma gets a comma of its own, so
/// a comment can sit on either side of it.
#[test]
fn a_comment_before_a_comma_goes_only_with_its_own_row() {
    for (text, key, expected) in [
        // The new row takes the place of the old one, below the note.
        (
            "{\n  a = 1,\n  b = 2 # two\n\n  # note\n\n, c = 3 }",
            "b",
            "{\n  a = 1,\n\n  # note\n\n  c = 3 }",
        ),
        (
            "{\n  a = 1,\n  b = 2 # two\n  # below\n, c = 3 }",
            "b",
            "{\n  a = 1,\n  # below\n\n  c = 3 }",
        ),
        (
            "{\n  a = 1 # one\n, b = 2 # two\n, c = 3 }",
            "b",
            "{\n  a = 1 # one\n, c = 3 }",
        ),
        (
            "{\n  a = 1 # one\n, b = 2 # two\n}",
            "b",
            "{\n  a = 1 # one\n}",
        ),
        (
            "{\n  a = 1\n, b = 2 # two\n  # last\n}",
            "b",
            "{\n  a = 1\n\n  # last\n}",
        ),
        (
            "{\n  a = 1\n, # about b\n  b = 2 }",
            "a",
            "{\n # about b\n  b = 2 }",
        ),
        (
            "{\n  a = 1\n  # below\n, # about b\n  b = 2 }",
            "a",
            "{\n  # below\n\n # about b\n  b = 2 }",
        ),
        // It can have been there before b, which then joined its line.
        (
            "{\n  a = 1\n, b = 2, # last\n}",
            "b",
            "{\n  a = 1\n, # last\n}",
        ),
        ("{\n  a = 1\n, b = 2 }", "a", "{\n  b = 2 }"),
        // The line's end can be indented too. That must not add up.
        (
            "{\n    a = 1\n  , b = 2\n  , c = 3\n}",
            "b",
            "{\n    a = 1\n  , c = 3\n}",
        ),
        (
            "{\n    a = 1\n  , b = 2\n  , c = 3\n}",
            "a",
            "{\n    b = 2\n  , c = 3\n}",
        ),
        (
            "{\n  a = 1,\n  b = 2\n  ,\n  c = 3\n}",
            "b",
            "{\n  a = 1,\n\n  c = 3\n}",
        ),
        ("{\n  # about a\n  a = 1\n, b = 2 }", "a", "{\n  b = 2 }"),
        ("{ a = 1 , b = 2 }", "a", "{ b = 2 }"),
    ] {
        let mut doc: DocumentMut = format!("t = {text}\n").parse().unwrap();
        table(&mut doc, "t").unwrap().remove(key);
        assert_eq!(doc.to_string(), format!("t = {expected}\n"));
    }
}

/// An empty table and no table mean the same. The first can hold a comment.
#[test]
fn an_emptied_table_stays_only_for_its_own_comment() {
    for (text, stays) in [
        (INLINE, false),
        (DOTTED, false),
        (NESTED_DOTTED, false),
        (ALL_DOTTED, false),
        (SPREAD, false),
        (COMMENTED, true),
        (HEADED, true),
        (NO_LAST_COMMA, true),
        (NESTED, true),
        (DOTTED_ENTRY, true),
        (COMMA_FIRST, true),
    ] {
        let next = edit(text, &[FIRST, SECOND]);
        assert_eq!(options(&next), stays.then(toml::Table::new), "{next}");

        for kept in ["mine", "why", "chosen", "exact", "last", "paid", "daily"] {
            assert_eq!(next.contains(kept), text.contains(kept), "{kept}\n{next}");
        }
    }
}
