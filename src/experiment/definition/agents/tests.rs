//! The same preferences editor works without a session or a history database.

mod options;
mod pools;
mod setup;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use super::*;
use crate::experiment::session::Brief;

const EXAMPLE: &str = include_str!("../../../../examples/planning/agents.toml");

fn home(text: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join(FILE), text).unwrap();
    dir
}

#[test]
fn a_manual_edit_during_installation_checks_survives_publication() {
    let home = home(EXAMPLE);
    let mut setup = Setup::open(home.path()).unwrap();
    setup.limit(120).unwrap();
    let other = EXAMPLE.replace("max_elapsed_seconds = 300", "max_elapsed_seconds = 180");
    let result = setup.save_checked(Some(std::time::Duration::from_secs(1)), || {
        // A text editor may replace the file without taking the catalogue lock.
        let replacement = home.path().join("manual-edit");
        fs::write(&replacement, &other)?;
        fs::rename(replacement, setup.file())?;
        Ok(())
    });

    assert_eq!(fs::read_to_string(setup.file()).unwrap(), other);
    assert!(result.unwrap_err().to_string().contains("Preview again"));
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}

#[test]
fn defaults_can_be_previewed_and_edited_without_a_terminal_or_database() {
    let home = home(EXAMPLE);
    let path = home.path().join(FILE);
    let mut edit = Preferences::load(home.path()).unwrap();
    let old = fs::File::open(&path).unwrap();
    let first = edit.selected.clone();
    assert_eq!(first.agents.len(), 2);
    assert!(first.describe(Role::Reviewer).contains("claude-fable"));

    edit.choose(Role::Planner, Some("codex-astra".into()))
        .unwrap();
    assert_eq!(edit.profile(Role::Reviewer).unwrap().0, "claude-fable");
    edit.choose(Role::Reviewer, None).unwrap();
    assert_eq!(edit.profile(Role::Reviewer).unwrap().0, "codex-astra");
    assert!(
        edit.selected
            .describe(Role::Reviewer)
            .contains("same as planner")
    );
    assert!(
        edit.selected
            .describe(Role::Planner)
            .contains("reasoning effort high")
    );
    assert_eq!(edit.selected.agents.len(), 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), EXAMPLE);
    edit.save_defaults(Conflicts::Refuse).unwrap();

    let next = Preferences::load(home.path()).unwrap();
    assert_eq!(next.selected, edit.selected);
    assert_ne!(next.digest(), edit.digest());
    assert_eq!(next.seconds(), 300);
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved.split("[roles]").next(),
        EXAMPLE.split("[roles]").next()
    );
    assert!(!saved.contains("methodology_reviewer"));
    assert_ne!(
        fs::metadata(&path).unwrap().ino(),
        old.metadata().unwrap().ino()
    );
    assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}

#[test]
fn inline_roles_and_operator_comments_survive_a_change() {
    let start = EXAMPLE.split("[roles]").next().unwrap();
    for text in [
        format!("{start}[roles]\nplanner = 'codex-sol' # keep my comment\n"),
        format!("roles = {{ planner = 'codex-sol' }} # keep my comment\n{start}"),
    ] {
        let home = home(&text);
        let mut editor = Preferences::load(home.path()).unwrap();
        editor
            .choose(Role::Planner, Some("codex-astra".into()))
            .unwrap();
        editor
            .choose(Role::Reviewer, Some("claude-fable".into()))
            .unwrap();
        editor.save_defaults(Conflicts::Refuse).unwrap();
        let saved = fs::read_to_string(home.path().join(FILE)).unwrap();
        assert!(saved.contains("# keep my comment"));
        assert_eq!(
            Preferences::load(home.path()).unwrap().selected,
            editor.selected
        );
    }
}

#[test]
fn setup_edits_only_the_note_and_keeps_explicit_defaults() {
    let text = "version = 1\n[agents.daily]\nprovider = 'codex'\nmodel = 'offline'\n\
                cost = 'unknown' # waiting for the invoice\n\
                options = {} # use the provider defaults\n\
                description = 'Before' # private\n";
    let home = home(text);
    let mut setup = Setup::open(home.path()).unwrap();
    setup.note("daily", Some("After")).unwrap();
    setup.save().unwrap();
    let saved = fs::read_to_string(home.path().join(FILE)).unwrap();
    assert_eq!(saved, text.replace("'Before'", "\"After\""));
}

#[test]
fn returning_to_inherited_choices_keeps_them_implicit() {
    let text = EXAMPLE
        .replace("max_elapsed_seconds = 300\n", "")
        .replace("planner = \"codex-sol\"\n", "")
        .replace('\n', "\r\n");
    let home = home(&text);
    let mut setup = Setup::open(home.path()).unwrap();
    setup.choose(Role::Planner, Some("codex-astra")).unwrap();
    setup.choose(Role::Planner, Some("codex-sol")).unwrap();
    assert_eq!(setup.text().unwrap(), text);
    setup.limit(60).unwrap();
    setup.limit(300).unwrap();
    assert_eq!(setup.text().unwrap(), text);
    assert!(setup.changes().is_empty());
    assert!(!setup.save().unwrap());

    Preferences::load(home.path())
        .unwrap()
        .save_defaults(Conflicts::Refuse)
        .unwrap();
    assert_eq!(fs::read_to_string(home.path().join(FILE)).unwrap(), text);
}

#[test]
fn unresolved_roles_and_worker_reserve_names_even_in_an_empty_catalog() {
    let home = home(
        "version = 1\nworker = 'codex-sol'\n[roles]\n\
         planner = 'codex-sol-2'\nmethodology_reviewer = 'codex-sol-3'\n",
    );
    let mut setup = Setup::open(home.path()).unwrap();
    let profile = Profile {
        provider: crate::experiment::worker::Provider::Codex,
        model: "gpt-6.2-sol".into(),
        options: Default::default(),
    };
    let name = setup.add(profile, &BTreeMap::new()).unwrap();
    assert_eq!(name, "codex-sol-4");
    assert_eq!(setup.names(), [name]);
}

#[test]
fn stale_or_replaced_files_are_never_overwritten() {
    let home = home(EXAMPLE);
    let file = home.path().join(FILE);
    let mut stale = Preferences::load(home.path()).unwrap();
    let mut writer = Preferences::load(home.path()).unwrap();
    writer.choose(Role::Reviewer, None).unwrap();
    writer.save_defaults(Conflicts::Refuse).unwrap();
    let retained = fs::read(&file).unwrap();
    stale
        .choose(Role::Planner, Some("claude-opus".into()))
        .unwrap();
    assert!(stale.save_defaults(Conflicts::Replace).is_err());
    assert_eq!(fs::read(&file).unwrap(), retained);

    let target = home.path().join("elsewhere.toml");
    fs::rename(&file, &target).unwrap();
    symlink(&target, &file).unwrap();
    assert!(writer.save_defaults(Conflicts::Replace).is_err());
    assert!(Preferences::load(home.path()).is_err());
    assert!(file.is_symlink());
    assert_eq!(fs::read(target).unwrap(), retained);
}

#[test]
fn simultaneous_writers_publish_exactly_one_preview() {
    let home = home(EXAMPLE);
    let start = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        ["codex-sol", "claude-opus"]
            .map(|name| {
                scope.spawn(|| {
                    let mut editor = Preferences::load(home.path()).unwrap();
                    editor.choose(Role::Reviewer, Some(name.into())).unwrap();
                    start.wait();
                    editor
                        .save_defaults(Conflicts::Refuse)
                        .map(|_| editor.selected)
                })
            })
            .map(|job| job.join().unwrap())
    });
    let mut saved = results.into_iter().filter_map(Result::ok);
    let actual = Preferences::load(home.path()).unwrap().selected;
    assert_eq!(saved.next(), Some(actual));
    assert!(saved.next().is_none());
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}

#[test]
fn a_running_owner_never_blocks_saving_defaults() {
    let home = home(EXAMPLE);
    let _owner = crate::experiment::service::HomeLock::held(home.path());
    let mut editor = Preferences::load(home.path()).unwrap();
    editor.choose(Role::Reviewer, None).unwrap();
    editor.save_defaults(Conflicts::Refuse).unwrap();
    assert_eq!(
        Preferences::load(home.path()).unwrap().selected,
        editor.selected
    );
}

#[test]
fn importing_a_conflict_requires_an_explicit_decision_and_preserves_other_profiles() {
    let home = home(EXAMPLE);
    let mut editor = Preferences::load(home.path()).unwrap();
    let mut imported = editor.env.agents["codex-astra"].clone();
    imported.profile.model = "another-model".into();
    editor
        .selected
        .agents
        .insert("codex-sol".into(), imported.profile.clone());
    assert_eq!(editor.conflicts().len(), 1);
    assert!(editor.conflicts()[0].contains("gpt-6.2-sol"));
    assert!(editor.conflicts()[0].contains("another-model"));
    assert!(editor.save_defaults(Conflicts::Refuse).is_err());
    assert_eq!(fs::read_to_string(home.path().join(FILE)).unwrap(), EXAMPLE);
    editor.save_defaults(Conflicts::Replace).unwrap();
    let reloaded = Preferences::load(home.path()).unwrap();
    assert_eq!(reloaded.env.agents.len(), 4);
    assert_eq!(reloaded.env.agents["codex-sol"], imported);
    assert_eq!(
        reloaded.env.agents["codex-astra"],
        editor.env.agents["codex-astra"]
    );
}

#[test]
fn roles_distinguish_an_identical_pinned_profile_from_following_the_planner() {
    let same = EXAMPLE.replace("claude-fable-5", "claude-opus-4-6");
    let home = home(&same);
    let mut p = Preferences::load(home.path()).unwrap();
    p.choose(Role::Planner, Some("claude-opus".into())).unwrap();
    assert_eq!(p.selected.agents.len(), 2);
    assert_eq!(
        p.selected.agents["claude-opus"],
        p.selected.agents["claude-fable"]
    );
    assert_eq!(p.profile(Role::Reviewer).unwrap().0, "claude-fable");
    p.choose(Role::Reviewer, Some("claude-opus".into()))
        .unwrap();
    p.choose(Role::Planner, Some("codex-sol".into())).unwrap();
    assert_eq!(p.profile(Role::Reviewer).unwrap().0, "claude-opus");
    p.restore();
    assert_eq!(p.profile(Role::Reviewer).unwrap().0, "claude-fable");
    assert_eq!(p.profile(Role::Planner).unwrap().0, "codex-sol");
}

#[test]
fn private_settings_reject_unregistered_or_misplaced_capabilities() {
    for (old, invalid) in [
        ("[providers.codex]", "[codex]"),
        ("[providers.claude]", "[providers.other]"),
        ("[providers.codex]", "[providers.codex]\nmodel = 'other'"),
        (
            "[providers.claude]",
            "[providers.claude]\nsandbox = 'read-only'",
        ),
        ("2.1.353", "2.1.352"),
        ("read-only", "write"),
        ("gpt-6.2-sol", "--flag"),
        ("claude-fable-5", "latest"),
        (
            "claude-fable-5\"",
            "claude-fable-5\", options = { reasoning_effort = 'high' }",
        ),
        ("reasoning_effort", "args"),
        ("high", "unknown"),
        ("codex-astra", "scripted-ordered"),
        ("codex-astra", "Not a profile"),
        ("[roles]", "[roles]\nworker = 'codex-sol'"),
        ("max_elapsed_seconds = 300", "max_elapsed_seconds = 301"),
    ] {
        let text = EXAMPLE.replace(old, invalid);
        let home = home(&text);
        assert!(Preferences::load(home.path()).is_err(), "{invalid}");
        assert!(Selection::initial(home.path(), None).is_none());
        assert_eq!(fs::read_to_string(home.path().join(FILE)).unwrap(), text);
    }
}

/// Rows saved before Claude Code had options. Loading compares the bytes,
/// so a new optional setting must stay absent instead of becoming null.
#[test]
fn saved_draft_settings_keep_their_original_bytes() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE drafts(id TEXT PRIMARY KEY);")
        .unwrap();
    let codex = r#"{"roles":{"planner":"careful","methodology_reviewer":null},"agents":{"careful":{"provider":"codex","model":"gpt-6.2-sol","options":{"reasoning_effort":"high"}}}}"#;
    let claude = r#"{"roles":{"planner":"careful","methodology_reviewer":null},"agents":{"careful":{"provider":"claude","model":"claude-sonnet-4-6"}}}"#;

    for (draft, text) in [("codex", codex), ("claude", claude)] {
        db.execute("INSERT INTO drafts VALUES (?)", [draft])
            .unwrap();
        let selected: Selection = serde_json::from_str(text).unwrap();
        storage::Stored::write(&db, draft, &selected).unwrap();
        db.execute(
            "UPDATE draft_agents SET settings=? WHERE draft=?",
            [text, draft],
        )
        .unwrap();
        let stored = storage::Stored::read(&db, draft).unwrap();
        assert_eq!(stored.selection.unwrap(), selected);
        assert_eq!(serde_json::to_string(&selected).unwrap(), text);
    }

    // One spelling per selection. An explicit null is a different row.
    let null = codex.replace("\"high\"", "null");
    db.execute(
        "UPDATE draft_agents SET settings=? WHERE draft='codex'",
        [null],
    )
    .unwrap();
    assert!(storage::Stored::read(&db, "codex").is_err());
}

#[test]
fn a_saved_profile_can_select_a_model_but_cannot_supply_machine_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("question.toml");
    let brief = Brief::new("Why?", None, false).unwrap();
    let plain = brief.definition().unwrap();
    let portable = "[roles]\nplanner='one'\n[agents.one]\nprovider='codex'\nmodel='offline'\n";
    std::fs::write(&path, format!("{plain}{portable}")).unwrap();
    let (opened, _, selected) = Brief::open(&path).unwrap();
    assert_eq!(opened, brief);
    assert_eq!(opened.definition().unwrap(), plain);
    let shared = opened.export(selected.as_ref()).unwrap();
    assert!(shared.contains("[agents.one]"));
    assert!(!shared.contains("methodology_reviewer"));
    assert!(Brief::frozen(&shared).is_err());

    for tail in [
        "executable = 'other'",
        "cli_version = '0.179.0'",
        "sandbox = 'read-only'",
        "login = 'elsewhere'",
        "options = { args = ['--flag'] }",
        "options = { reasoning_effort = 'unrecognized' }",
        "[providers.codex]\nexecutable = 'other'",
        "[agents.unused]\nprovider = 'codex'\nmodel = 'offline'",
        "[limits]\nmax_elapsed_seconds = 1",
    ] {
        std::fs::write(&path, format!("{plain}{portable}{tail}\n")).unwrap();
        assert!(Brief::open(&path).is_err(), "{tail}");
    }

    for extra in [
        "[roles]\nplanner='absent'",
        "worker='one'",
        "max_elapsed_seconds=30",
        "[roles]\nplanner='one'\n[agents.one]\nprovider='unknown'\nmodel='offline'",
    ] {
        std::fs::write(&path, format!("{plain}{extra}\n")).unwrap();
        assert!(Brief::open(&path).is_err(), "{extra}");
    }
}
