//! One Claude model under two names, from the private file to an export.
//! No program runs here. Every effort is only ever a request.

use super::*;
use crate::experiment::worker::Provider;

const TWO: &str = "version = 1\n\n[providers.claude]\nexecutable = 'claude'\ncli_version = '2.1.353'\n\n\
    [agents.quick] # short questions\nprovider = 'claude'\nmodel = 'claude-sonnet-4-6'\n\
    options = { effort = 'low' }\n\n\
    [agents.careful]\nprovider = 'claude'\nmodel = 'claude-sonnet-4-6'\n\
    options = { effort = 'high' } # proofs\ncost = 'medium'\ndescription = 'For proofs.' # private\n\n\
    [pools.both]\nagents = ['quick', 'careful']\n\n\
    [roles]\nplanner = 'quick'\nmethodology_reviewer = 'careful'\n";

/// Change one option the way setup does, by its key and a typed word.
fn request(setup: &mut Setup, name: &str, value: Option<&str>) -> Result<(), Error> {
    let setting = setup.settings(name)[0];
    let profile = setup.profile(name).unwrap().with(setting, value);
    setup.reassign(name, profile.ok_or_else(|| invalid("not a choice"))?)
}

fn read(home: &Path) -> String {
    fs::read_to_string(home.join(FILE)).unwrap()
}

#[test]
fn quick_and_careful_survive_setup_a_draft_an_export_and_its_import() {
    let start = TWO.replace("options = { effort = 'low' }\n", "").replace(
        "options = { effort = 'high' } # proofs\n",
        "options = {} # proofs\n",
    );
    let start = start.replace("['quick', 'careful']", "['quick']");
    let home = home(&start);
    let mut setup = Setup::open(home.path()).unwrap();
    request(&mut setup, "quick", Some("low")).unwrap();
    request(&mut setup, "careful", Some("high")).unwrap();
    let text = setup.changes().join("\n");

    for part in [
        "quick · Claude Code · claude-sonnet-4-6 → Claude Code · claude-sonnet-4-6 · requested effort low · cost unknown",
        "careful · Claude Code · claude-sonnet-4-6 → Claude Code · claude-sonnet-4-6 · requested effort high · cost unknown",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }

    setup.save().unwrap();
    let saved = read(home.path());
    assert!(saved.contains("[agents.quick] # short questions"));
    assert!(
        saved.contains("options = { effort = \"high\" } # proofs"),
        "{saved}"
    );

    // The draft keeps both, byte for byte, without the rating or the note.
    let selected = Preferences::load(home.path()).unwrap().selected;
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE drafts(id TEXT PRIMARY KEY); INSERT INTO drafts VALUES ('one');",
    )
    .unwrap();
    storage::Stored::write(&db, "one", &selected).unwrap();
    let pinned = storage::Stored::read(&db, "one").unwrap().selection;
    assert_eq!(pinned.as_ref(), Some(&selected));
    let row: String = db
        .query_row("SELECT settings FROM draft_agents", [], |row| row.get(0))
        .unwrap();
    assert!(row.contains(r#""options":{"effort":"low"}"#), "{row}");
    assert!(
        !row.contains("null}") && !row.contains("reasoning"),
        "{row}"
    );

    let brief = Brief::new("Why?", None, false).unwrap();
    let shared = brief.export(pinned.as_ref()).unwrap();
    let path = home.path().join("question.toml");
    fs::write(&path, &shared).unwrap();
    assert_eq!(Brief::open(&path).unwrap().2, Some(selected));

    for private in ["proofs", "cost", "2.1.353", "executable"] {
        assert!(!shared.contains(private), "{private}\n{shared}");
    }
}

#[test]
fn only_a_real_change_clears_the_rating_and_note() {
    let home = home(TWO);
    let mut setup = Setup::open(home.path()).unwrap();
    request(&mut setup, "careful", Some("high")).unwrap();
    assert!(setup.changes().is_empty());
    assert!(!setup.save().unwrap());
    assert_eq!(read(home.path()), TWO);

    request(&mut setup, "careful", Some("max")).unwrap();
    assert_eq!(
        setup.text().unwrap(),
        TWO.replace("'high'", "\"max\"")
            .replace("cost = 'medium'\n", "")
            .replace("description = 'For proofs.' # private\n", "")
    );
    setup.save().unwrap();

    // Clearing removes the key and never names a default. The comment is
    // the operator's, so the empty table stays to hold it.
    let mut setup = Setup::open(home.path()).unwrap();
    request(&mut setup, "careful", None).unwrap();
    setup.save().unwrap();
    let saved = read(home.path());
    assert!(saved.contains("options = {} # proofs\n"), "{saved}");
    assert!(saved.contains("options = { effort = 'low' }\n"), "{saved}");
    assert!(!saved.contains("default"), "{saved}");
}

/// A person can also spread one profile over several lines.
#[test]
fn an_edit_in_a_multi_line_profile_leaves_each_comment_on_its_line() {
    let spread = "careful = {\n  provider = 'claude', # mine\n  model = 'claude-sonnet-4-6',\n  \
                  options = { effort = 'high' }, # proofs\n  cost = 'medium', # guess\n} # last\n";
    let home = home(&format!(
        "version = 1\n[providers.claude]\nexecutable = 'claude'\ncli_version = '2.1.353'\n\
         [agents]\n{spread}"
    ));

    for (value, expected) in [
        (
            Some("max"),
            "options = { effort = \"max\" }, # proofs\n} # last\n",
        ),
        (None, "options = {}, # proofs\n} # last\n"),
    ] {
        let mut setup = Setup::open(home.path()).unwrap();
        request(&mut setup, "careful", value).unwrap();
        setup.save().unwrap();
        let saved = read(home.path());
        assert!(saved.contains("provider = 'claude', # mine\n"), "{saved}");
        assert!(saved.ends_with(expected), "{saved}");
    }
}

/// The first option takes the place of the rating it resets. No comment
/// on the rating may pass for one on the option.
#[test]
fn a_first_option_never_adopts_the_comment_of_the_rating_it_resets() {
    let start = "version = 1\n\n[providers.claude]\nexecutable = 'claude'\ncli_version = '2.1.353'\n\n\
                 [agents]\ncareful = {\n  provider = 'claude', # provider note\n  \
                 model = 'claude-sonnet-4-6', # model note\n";
    let end = "} # profile note\n";

    for (note, rating) in [
        ("", "  cost = 'low', # old rating\n"),
        (
            "\n  # Agreed with the team.\n\n",
            "  cost = 'low', # old rating\n",
        ),
        ("", "  # why\n  cost = 'low', # old rating\n"),
        ("", "  description = 'Deep', cost = 'low', # old rating\n"),
    ] {
        let home = home(&[start, note, rating, end].concat());

        for (value, options, described) in [
            (
                Some("high"),
                "  options = { effort = \"high\" } ,\n",
                "careful · Claude Code · claude-sonnet-4-6 · requested effort high · cost unknown",
            ),
            (
                None,
                "",
                "careful · Claude Code · claude-sonnet-4-6 · cost unknown",
            ),
        ] {
            let mut setup = Setup::open(home.path()).unwrap();
            request(&mut setup, "careful", value).unwrap();
            assert!(setup.save().unwrap());
            let saved = read(home.path());
            assert_eq!(saved, [start, note, options, end].concat());

            // The same choice again, from the file as it was read back.
            let mut setup = Setup::open(home.path()).unwrap();
            assert_eq!(setup.describe("careful"), described);
            request(&mut setup, "careful", value).unwrap();
            assert!(!setup.save().unwrap());
            assert_eq!(read(home.path()), saved);
        }
    }
}

/// A new selection drops the rating and note too, so one save removes
/// several rows. The person's own comment belongs to none of them.
#[test]
fn a_standalone_comment_outlives_every_row_that_one_save_removes() {
    let note = "\n# Agreed with the team in December.\n\n";

    for (above, below) in [
        ("cost = 'medium'\n", "options = { effort = 'high' }\n"),
        (
            "cost = 'low'\ndescription = 'Deep'\n",
            "options.effort = 'high'\n",
        ),
        (
            "options.effort = 'high'\ndescription = 'Deep'\n",
            "cost = 'low'\n",
        ),
    ] {
        let profile = "[agents.careful]\nprovider = 'claude'\nmodel = 'claude-sonnet-4-6'\n";

        for value in [None, Some("max")] {
            let home = home(&["version = 1\n", profile, above, note, below].concat());
            let mut setup = Setup::open(home.path()).unwrap();
            request(&mut setup, "careful", value).unwrap();
            setup.save().unwrap();
            let saved = read(home.path());
            assert_eq!(saved.matches(note.trim()).count(), 1, "{saved}");
            assert!(
                !saved.contains("cost") && !saved.contains("Deep"),
                "{saved}"
            );
        }
    }
}

/// A row added below a moved note must not adopt it. Otherwise the next
/// save takes the note along with that row.
#[test]
fn a_standalone_comment_outlives_a_row_added_below_it() {
    let profile = "[agents.careful]\nprovider = 'claude'\nmodel = 'claude-sonnet-4-6'\n";
    let comment = "# Agreed with the team in December.";

    for options in ["options = { effort = 'high' }", "options.effort = 'high'"] {
        let home = home(&format!("version = 1\n{profile}\n{comment}\n\n{options}\n"));

        for (value, cost) in [
            (None, Cost::Low),
            (Some("max"), Cost::Unknown),
            (None, Cost::High),
            (Some("low"), Cost::Unknown),
        ] {
            let mut setup = Setup::open(home.path()).unwrap();
            request(&mut setup, "careful", value).unwrap();
            setup.rate("careful", cost).unwrap();
            setup.save().unwrap();
            let saved = read(home.path());
            assert_eq!(saved.matches(comment).count(), 1, "{saved}");
            assert!(!saved.contains("\n\n\n\n"), "blank lines pile up\n{saved}");
        }
    }
}

/// Without a last comma, the note belongs to the row above it. That row can
/// go in the same save that adds one below the note.
#[test]
fn a_standalone_comment_outlives_the_last_row_of_an_inline_profile() {
    let comment = "# Agreed with the team in December.";
    let profile = "[agents]\ncareful = {\n  provider = 'claude',\n  model = 'claude-sonnet-4-6',\n";

    for (row, end) in [
        ("cost = 'medium'", "\n"),
        ("cost = 'medium'", ""),
        ("cost = 'medium',", "\n"),
        ("cost = 'medium', description = 'Deep' # why", "\n"),
    ] {
        let home = home(&format!(
            "version = 1\n\n{profile}  {row}\n\n  {comment}\n{end}}}\n"
        ));

        for (value, cost) in [
            (Some("max"), Cost::Unknown),
            (None, Cost::Low),
            (Some("high"), Cost::Unknown),
            (None, Cost::Unknown),
        ] {
            let mut setup = Setup::open(home.path()).unwrap();
            request(&mut setup, "careful", value).unwrap();
            setup.rate("careful", cost).unwrap();
            setup.save().unwrap();
            let saved = read(home.path());
            assert_eq!(saved.matches(comment).count(), 1, "{saved}");
            assert_eq!(saved.contains("cost"), cost != Cost::Unknown, "{saved}");
            assert!(!saved.contains("why"), "{saved}");
        }
    }
}

#[test]
fn a_hand_written_pair_that_is_not_confirmed_is_named() {
    let text = TWO.replace("'high'", "'xhigh'");

    for (model, advice) in [
        (
            "claude-sonnet-4-6",
            "Remove that option or choose another value",
        ),
        ("claude-opus-4-7", "Remove that option"),
    ] {
        // Only careful changes, since quick would be named first.
        let (rest, careful) = text.split_at(text.find("careful").unwrap());
        let home = home(&[rest, &careful.replace("claude-sonnet-4-6", model)].concat());
        let error = Setup::open(home.path()).err().unwrap().to_string();
        let expected =
            format!("agents.careful: {model} is not confirmed for effort xhigh. {advice}");
        assert!(error.trim_end().ends_with(&expected), "{error}");
    }
}

#[test]
fn a_draft_keeps_its_row_when_a_new_selection_is_not_confirmed() {
    let home = home(TWO);
    let mut selected = Preferences::load(home.path()).unwrap().selected;
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE drafts(id TEXT PRIMARY KEY); INSERT INTO drafts VALUES ('one');",
    )
    .unwrap();
    storage::Stored::write(&db, "one", &selected).unwrap();

    let row = || -> (i64, String) {
        let sql = "SELECT revision, settings FROM draft_agents WHERE draft = 'one'";
        db.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
    };

    let before = row();
    let careful = selected.agents.get_mut("careful").unwrap();
    careful.options = toml::from_str("effort = 'xhigh'").unwrap();
    assert!(storage::Stored::write(&db, "one", &selected).is_err());
    assert_eq!(row(), before);
}

#[test]
fn a_pool_refuses_an_option_that_makes_two_members_identical() {
    let home = home(TWO);
    let mut setup = Setup::open(home.path()).unwrap();
    let error = request(&mut setup, "careful", Some("low"))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("quick and careful are the same assignment"),
        "{error}"
    );
    assert!(setup.changes().is_empty());
    request(&mut setup, "careful", Some("medium")).unwrap();
}

#[test]
fn an_option_that_blocks_a_model_explains_how_to_clear_it() {
    let text = TWO.replace("claude-sonnet-4-6", "claude-fable-5");
    let home = home(&text.replace("'high'", "'xhigh'"));
    let mut setup = Setup::open(home.path()).unwrap();
    let before = setup.profile("careful").unwrap().clone();

    for (model, reason) in [
        (
            "claude-opus-4-6",
            "claude-opus-4-6 is not confirmed for effort xhigh. First choose Effort and type default to clear it, then change the model",
        ),
        ("claude-opus-4-7", "not confirmed for effort xhigh"),
        ("claude-fable-5-20260101", "not confirmed for effort xhigh"),
        ("opus", "check the exact model ID"),
    ] {
        let mut next = before.clone();
        next.model = model.into();
        let error = setup.reassign("careful", next).unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
        assert_eq!(setup.profile("careful"), Some(&before));
        assert!(setup.changes().is_empty());
    }

    // The way out that it names works, also for a model without choices.
    request(&mut setup, "careful", None).unwrap();
    let mut next = setup.profile("careful").unwrap().clone();
    next.model = "claude-opus-4-7".into();
    setup.reassign("careful", next).unwrap();
    assert!(setup.settings("careful").is_empty());
}

#[test]
fn a_conflicting_import_replaces_the_options_of_another_provider() {
    let home = home(EXAMPLE);
    let mut editor = Preferences::load(home.path()).unwrap();
    let quick: Profile = toml::from_str(
        "provider = 'claude'\nmodel = 'claude-sonnet-4-6'\noptions = { effort = 'low' }\n",
    )
    .unwrap();
    let astra = editor.selected.agents.insert("codex-astra".into(), quick);
    assert!(astra.is_none());
    editor.selected.roles.planner = Some("codex-astra".into());
    editor.selected.prune();
    editor.save_defaults(Conflicts::Replace).unwrap();
    let saved = Preferences::load(home.path()).unwrap();
    let profile = saved.profile(Role::Planner).unwrap().1;
    assert_eq!(profile.provider, Provider::Claude);
    assert_eq!(
        profile.describe(),
        "Claude Code · claude-sonnet-4-6 · requested effort low"
    );
    assert!(!read(home.path()).contains("reasoning_effort"));
}

/// Each line would run under other terms than the ones it seems to state.
#[test]
fn neither_settings_nor_drafts_nor_imports_accept_a_loose_option() {
    let quick = "options = { effort = 'low' }";
    let brief = Brief::new("Why?", None, false)
        .unwrap()
        .definition()
        .unwrap();
    let portable = "[roles]\nplanner = 'one'\n[agents.one]\nprovider = 'claude'\nmodel = 'claude-sonnet-4-6'\n";

    for wrong in [
        "options = { effort = 'xhigh' }",
        "options = { effort = 'ultracode' }",
        "options = { effort = 'High' }",
        "options = { effort = '' }",
        "options = { effort = 'default' }",
        "options = { effort = 3 }",
        "options = { effort = ['low'] }",
        "options = { effort = { low = {} } }",
        "options = 'low'",
        "options = { reasoning_effort = 'low' }",
        "options = { effort = 'low', reasoning_effort = 'low' }",
        "options = { effort = 'low', effort = 'low' }",
        "options = { effort = 'low', args = ['--effort', 'max'] }",
        "options = { level = 'low' }",
        "effort = 'low'",
    ] {
        let text = TWO.replace(quick, wrong);
        let home = home(&text);
        assert!(Preferences::load(home.path()).is_err(), "{wrong}");
        assert!(Setup::open(home.path()).is_err(), "{wrong}");
        assert_eq!(read(home.path()), text);

        let path = home.path().join("question.toml");
        fs::write(&path, format!("{brief}{portable}{wrong}\n")).unwrap();
        assert!(Brief::open(&path).is_err(), "{wrong}");
        fs::write(&path, format!("{brief}{portable}{quick}\n")).unwrap();
        assert!(Brief::open(&path).is_ok());
    }

    for wrong in ["effort = 'high'", "reasoning_effort = 'max'"] {
        let home = home(&EXAMPLE.replace("reasoning_effort = \"high\"", wrong));
        assert!(Preferences::load(home.path()).is_err(), "{wrong}");
    }
}
