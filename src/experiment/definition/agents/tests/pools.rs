//! A pool limits who may be asked. Ratings and notes never leave this file.

use super::*;

const POOLED: &str = include_str!("../../../../../examples/planning/perspectives-92/agents.toml");

fn load(text: &str) -> (tempfile::TempDir, Preferences) {
    let home = home(text);
    let preferences = Preferences::load(home.path()).unwrap();
    (home, preferences)
}

fn rejected(old: &str, new: &str) -> String {
    let text = POOLED.replace(old, new);
    assert_ne!(text, POOLED, "{old}");
    let home = home(&text);
    Preferences::load(home.path()).err().expect(new).to_string()
}

#[test]
fn a_pool_keeps_its_order_and_defaults_to_one_agent_at_a_time() {
    let (_home, p) = load(POOLED);
    let (name, pool) = p.selected.pool().unwrap();
    assert_eq!(name, "research");
    assert_eq!(pool.agents, ["codex-sol", "codex-astra", "claude-fable"]);
    assert_eq!(p.parallel(), Some(2));
    assert_eq!(p.selected.agents.len(), 3);

    let (_home, p) = load(&POOLED.replace("max_parallel = 2\n", ""));
    assert_eq!(p.parallel(), Some(1));
}

#[test]
fn unusable_pools_are_refused_by_name_before_any_question() {
    let members = r#"["codex-sol", "codex-astra", "claude-fable"]"#;
    for (old, new, why) in [
        (members, "[]", "at least one agent"),
        (members, r#"["codex-sol", "absent"]"#, "not in [agents]"),
        (members, r#"["codex-sol", "codex-sol"]"#, "listed twice"),
        ("max_parallel = 2", "max_parallel = 0", "at least 1"),
        ("max_parallel = 2", "max_parallel = -1", ""),
        ("max_parallel = 2", "parallel = 2", "parallel"),
        ("[pools.research]", "[pools.Research]", "pool names"),
        ("[roles]", "[roles]\nresearch_pool = 'other'", "named pool"),
        ("cost = \"low\"", "price = 1", "price"),
        ("Routine exploration", "Routine\\nexploration", "one-line"),
        ("Routine exploration", "\\u202eexploration", "one-line"),
    ] {
        let error = rejected(old, new);
        assert!(error.contains(why), "{new}: {error}");
    }
}

#[test]
fn private_values_are_omitted_from_catalog_errors() {
    for (old, new, hint) in [
        ("cost = \"low\"", "cost = 'free, expected PRIVATE'", "cost"),
        ("provider = \"codex\"", "provider = 'PRIVATE'", "provider"),
        (
            "effort = \"high\"",
            "effort = 'PRIVATE'",
            "reasoning_effort",
        ),
        (
            "model = \"claude-fable-5\"",
            "model = \"claude-fable-5\"\noptions = { effort = 'PRIVATE' }",
            "effort",
        ),
    ] {
        let error = rejected(old, new);
        assert!(error.contains("at line") && error.contains(hint), "{error}");
        assert!(
            error.contains("expected ") && !error.contains("PRIVATE"),
            "{error}"
        );
        assert!(!error.contains("free"), "{error}");
    }

    let error = rejected(
        "\"codex-astra\", \"claude-fable\"",
        "\"PRIVATE\", \"claude-fable\"",
    );
    assert!(
        error.contains("pools.research") && error.contains("member 2"),
        "{error}"
    );
    assert!(!error.contains("PRIVATE"), "{error}");
}

#[test]
fn an_alias_is_one_assignment_but_options_and_models_may_differ() {
    // The same provider, model and options under two names.
    let alias = POOLED.replace("gpt-6.3-astra", "gpt-6.2-sol");
    let (_home, p) = load(&alias);
    assert_eq!(p.selected.pool().unwrap().1.agents.len(), 3);
    let error = {
        let home = home(&alias.replace("options = { reasoning_effort = \"high\" }\n", ""));
        Preferences::load(home.path()).err().unwrap().to_string()
    };
    assert!(
        error.contains("codex-sol and codex-astra are the same assignment"),
        "{error}"
    );
}

#[test]
fn several_pools_need_a_choice_and_the_choice_can_be_remembered() {
    let text = POOLED.replace(
        "[roles]",
        "[pools.quick]\nagents = ['codex-sol'] # cheap\n\n[roles]",
    );
    let (home, mut p) = load(&text);
    assert!(p.selected.pool().is_none());
    assert!(!p.adopt_pool());
    p.choose_pool("quick").unwrap();
    assert_eq!(p.parallel(), Some(1));
    // The reviewer still needs its own profile.
    assert_eq!(p.selected.agents.len(), 2);
    p.save_defaults(Conflicts::Refuse).unwrap();
    let saved = fs::read_to_string(home.path().join(FILE)).unwrap();
    assert!(saved.contains("research_pool = \"quick\""));
    assert!(saved.contains("# cheap"));
    let again = Preferences::load(home.path()).unwrap();
    assert_eq!(again.selected, p.selected);
}

#[test]
fn remembering_a_role_neither_states_nor_forgets_the_pool() {
    let (home, mut p) = load(POOLED);
    p.choose(Role::Reviewer, None).unwrap();
    p.save_defaults(Conflicts::Refuse).unwrap();
    let saved = fs::read_to_string(home.path().join(FILE)).unwrap();
    assert!(!saved.contains("research_pool"));
    assert!(saved.contains("Reason through concurrency"));

    let stated = POOLED.replace("[roles]", "[roles]\nresearch_pool = \"research\"");
    let (home, mut p) = load(&stated);
    p.selected.roles.research_pool = None;
    p.selected.pools.clear();
    p.selected.prune();
    p.save_defaults(Conflicts::Refuse).unwrap();
    let saved = fs::read_to_string(home.path().join(FILE)).unwrap();
    assert!(saved.contains("research_pool = \"research\""));
}

#[test]
fn a_rating_belongs_to_the_exact_assignment_it_was_written_for() {
    let (_home, mut p) = load(POOLED);
    assert_eq!(p.cost("codex-astra"), Cost::High);
    assert_eq!(p.cost("codex-sol"), Cost::Low);
    assert_eq!(p.cost("absent"), Cost::Unknown);

    // The saved draft keeps its model after the operator reuses the name.
    let profile = p.selected.agents.get_mut("codex-astra").unwrap();
    profile.options = Default::default();
    assert_eq!(p.cost("codex-astra"), Cost::Unknown);
    p.selected.agents.get_mut("codex-sol").unwrap().model = "another-model".into();
    assert_eq!(p.cost("codex-sol"), Cost::Unknown);

    let (_home, p) = load(&POOLED.replace("cost = \"low\"\n", ""));
    assert_eq!(p.cost("codex-sol"), Cost::Unknown);
}

#[test]
fn replacing_a_profile_clears_its_rating_and_keeps_the_others() {
    let (home, mut p) = load(POOLED);
    p.selected.agents.get_mut("codex-sol").unwrap().model = "another-model".into();
    assert_eq!(p.conflicts().len(), 1);
    p.save_defaults(Conflicts::Replace).unwrap();
    let again = Preferences::load(home.path()).unwrap();
    assert_eq!(again.selected.agents, p.selected.agents);
    assert_eq!(again.cost("codex-sol"), Cost::Unknown);
    assert_eq!(again.cost("codex-astra"), Cost::High);
}

#[test]
fn a_saved_pool_survives_local_edits_under_the_lower_limit() {
    let (home, p) = load(POOLED);
    let saved = p.selected.clone();
    let file = home.path().join(FILE);
    let edited = POOLED
        .replace(
            r#"["codex-sol", "codex-astra", "claude-fable"]"#,
            r#"["claude-fable"]"#,
        )
        .replace("max_parallel = 2", "max_parallel = 1");
    fs::write(&file, edited).unwrap();
    let mut later = Preferences::load(home.path()).unwrap();
    later.use_saved(Some(&saved));
    assert_eq!(later.selected.pool(), saved.pool());
    assert_eq!(later.parallel(), Some(1));
    assert_eq!(later.conflicts().len(), 1);
    assert!(later.save_defaults(Conflicts::Refuse).is_err());

    // Without a local pool of that name, nothing says two are allowed.
    fs::write(&file, POOLED.replace("[pools.research]", "[pools.another]")).unwrap();
    let mut later = Preferences::load(home.path()).unwrap();
    later.use_saved(Some(&saved));
    assert_eq!(later.parallel(), Some(1));
    assert!(later.conflicts().is_empty());
}

#[test]
fn a_default_pool_never_gives_a_saved_name_another_meaning() {
    let (_home, mut p) = load(POOLED);
    let mut saved = p.selected.clone();
    saved.roles.research_pool = None;
    saved.pools.clear();
    saved.prune();
    p.use_saved(Some(&saved));
    assert!(p.selected.pool().is_none());
    assert!(p.adopt_pool());
    assert_eq!(p.selected.agents.len(), 3);

    saved.agents.get_mut("codex-sol").unwrap().model = "saved-model".into();
    p.use_saved(Some(&saved));
    assert!(!p.adopt_pool());
    // Chosen on purpose, the pool shows and uses the saved meaning.
    p.choose_pool("research").unwrap();
    assert_eq!(p.selected.agents["codex-sol"].model, "saved-model");
}

#[test]
fn exports_carry_the_pool_but_no_rating_or_note() {
    let (_home, p) = load(POOLED);
    let brief = Brief::new("Why?", None, false).unwrap();
    let text = brief.export(Some(&p.selected)).unwrap();
    assert!(text.contains("[pools.research]"));

    for private in ["cost", "low", "description", "Routine", "Reason through"] {
        assert!(!text.contains(private), "{private}\n{text}");
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("question.toml");
    fs::write(&path, &text).unwrap();
    assert_eq!(Brief::open(&path).unwrap().2, Some(p.selected.clone()));

    for (old, new) in [
        ("max_parallel = 2", "max_parallel = 0"),
        ("max_parallel = 2", "max_parallel = 2\ncost = 'low'"),
        (
            "model = \"claude-fable-5\"",
            "model = \"claude-fable-5\"\ncost = 'low'",
        ),
        ("[pools.research]", "[pools.other]"),
    ] {
        fs::write(&path, text.replace(old, new)).unwrap();
        assert!(Brief::open(&path).is_err(), "{new}");
    }

    // Selections without a pool keep the bytes that earlier builds saved.
    let (_home, plain) = load(EXAMPLE);
    let json = serde_json::to_string(&plain.selected).unwrap();
    assert!(!json.contains("pool"), "{json}");
}
