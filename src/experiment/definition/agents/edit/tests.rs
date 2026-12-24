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
const SPREAD: &str = "[agents.sol]\noptions = {\n  # about first\n  first = 'one',\n  \
                      # about second\n  second = 'two', # chosen\n}\n";

const FIRST: Change = ("first", Some("one"), None);
const SECOND: Change = ("second", Some("two"), None);

fn edit(text: &str, changes: &[Change]) -> String {
    let mut doc: DocumentMut = text.parse().unwrap();
    let sol = entry(&mut doc, "agents", "sol").unwrap();
    choose(sol, changes.iter().copied()).unwrap();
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
    for text in [INLINE, COMMENTED, HEADED, DOTTED, SPREAD] {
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
}

#[test]
fn an_option_is_set_in_place_and_an_absent_one_joins_the_same_table() {
    for text in [INLINE, COMMENTED, HEADED, DOTTED, SPREAD] {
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

/// An empty table and no table mean the same. The first can hold a comment.
#[test]
fn an_emptied_table_stays_only_for_its_own_comment() {
    for (text, stays) in [
        (INLINE, false),
        (DOTTED, false),
        (COMMENTED, true),
        (HEADED, true),
        (SPREAD, true),
    ] {
        let next = edit(text, &[FIRST, SECOND]);
        assert_eq!(options(&next), stays.then(toml::Table::new), "{next}");
        assert_eq!(next.contains("chosen"), stays, "{next}");
        assert_eq!(next.contains("why"), text.contains("why"), "{next}");
    }
}
