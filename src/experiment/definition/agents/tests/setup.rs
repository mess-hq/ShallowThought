//! The catalog editor without a terminal. PATH is always the test's own.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::*;
use crate::experiment::worker::{Options, Provider};

const POOLED: &str = include_str!("../../../../../examples/planning/perspectives-92/agents.toml");

fn bare() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn program(dir: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let file = dir.join(name);
    fs::write(&file, "never run").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    file
}

fn codex(model: &str) -> Profile {
    Profile {
        provider: Provider::Codex,
        model: model.into(),
        options: Options::default(),
    }
}

fn first_use(home: &Path) -> Setup {
    let mut setup = Setup::open(home).unwrap();
    setup
        .install(Provider::Codex, "/opt/example/bin/codex", "0.179.0")
        .unwrap();
    let name = setup.add(codex("gpt-6.2-sol"), &BTreeMap::new()).unwrap();
    setup.choose(Role::Planner, Some(&name)).unwrap();
    setup
}

fn read(home: &Path) -> String {
    fs::read_to_string(home.join(FILE)).unwrap()
}

#[test]
fn a_first_save_creates_a_private_file_and_leaves_the_campaign_worker_unset() {
    let root = bare();
    let home = root.path().join("home");
    let setup = first_use(&home);
    assert!(!setup.exists() && !home.exists());
    assert_eq!(setup.file(), home.join(FILE));
    let preview = setup.text().unwrap();
    assert!(!home.exists(), "a preview created the home");
    assert!(setup.save().unwrap());

    assert_eq!(read(&home), preview);
    assert_eq!(fs::metadata(&home).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(home.join(FILE)).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    assert_eq!(
        preview,
        "version = 1\n\n[providers]\ncodex = { executable = \"/opt/example/bin/codex\", \
         cli_version = \"0.179.0\", sandbox = \"read-only\" }\n\n[agents]\ncodex-sol = \
         { provider = \"codex\", model = \"gpt-6.2-sol\" }\n\n[roles]\nplanner = \"codex-sol\"\n"
    );

    let next = Preferences::load(&home).unwrap();
    assert_eq!(next.selected.roles.methodology_reviewer, None);
    assert_eq!(next.env.campaign_worker(), None);
    assert_eq!(next.seconds(), 300);
}

#[test]
fn of_two_creators_one_wins_and_the_other_must_look_again() {
    let home = bare();
    let start = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        ["gpt-6.2-sol", "gpt-6.3-astra"]
            .map(|model| {
                let (home, start) = (home.path(), &start);
                scope.spawn(move || {
                    let mut setup = first_use(home);
                    setup.reassign("codex-sol", codex(model)).unwrap();
                    let text = setup.text().unwrap();
                    start.wait();
                    setup.save().map(|_| text)
                })
            })
            .map(|job| job.join().unwrap())
    });
    let (won, lost): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
    assert_eq!((won.len(), lost.len()), (1, 1));
    assert_eq!(read(home.path()), *won[0].as_ref().unwrap());
    let error = lost[0].as_ref().unwrap_err().to_string();
    assert!(error.contains("Preview again"), "{error}");
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}

#[test]
fn a_running_owner_blocks_neither_the_first_file_nor_an_edit() {
    let home = bare();
    let _owner = crate::experiment::service::HomeLock::held(home.path());
    assert!(first_use(home.path()).save().unwrap());
    let mut setup = Setup::open(home.path()).unwrap();
    setup.limit(120).unwrap();
    assert!(setup.save().unwrap());
    assert_eq!(Preferences::load(home.path()).unwrap().seconds(), 120);
}

#[test]
fn an_unassigned_profile_and_every_comment_survive() {
    let home = home(POOLED);
    let mut setup = Setup::open(home.path()).unwrap();
    let spare = setup.add(codex("gpt-6.2-luna"), &BTreeMap::new()).unwrap();
    assert_eq!(spare, "codex-luna");
    setup.save().unwrap();

    let added = "\n[agents.codex-luna]\nprovider = \"codex\"\nmodel = \"gpt-6.2-luna\"\n";
    let saved = read(home.path());
    assert_eq!(saved.matches(added).count(), 1, "{saved}");
    assert_eq!(saved.replace(added, ""), POOLED);
    let again = Setup::open(home.path()).unwrap();
    assert_eq!(again.profile(&spare), Some(&codex("gpt-6.2-luna")));
    assert!(again.changes().is_empty());

    // The same edit through a draft's selection would have dropped it.
    let selected = Preferences::load(home.path()).unwrap().selected;
    assert!(!selected.agents.contains_key(&spare));
}

#[test]
fn edits_stay_inside_the_layout_a_person_chose() {
    let headed = "version = 1 # mine\n\n[agents.sol] # daily\nprovider = 'codex'\n\
                  model = 'gpt-6.2-sol' # checked\ncost = 'low'\n\n[providers.codex]\n\
                  executable = 'codex'\ncli_version = '0.179.0'\nsandbox = 'read-only'\n";
    let inline = "version = 1 # mine\nagents = { sol = { provider = 'codex', model = 'gpt-6.2-sol', \
                  cost = 'low' } } # daily\nproviders = { codex = { executable = 'codex', \
                  cli_version = '0.179.0', sandbox = 'read-only' } } # checked\n";

    for text in [headed, inline] {
        let home = home(text);
        let mut setup = Setup::open(home.path()).unwrap();
        setup
            .install(Provider::Claude, "/opt/claude", "2.1.353")
            .unwrap();
        setup.add(codex("gpt-6.3-astra"), &BTreeMap::new()).unwrap();
        setup.note("sol", Some("Quick checks.")).unwrap();
        setup.limit(60).unwrap();
        setup.save().unwrap();

        let saved = read(home.path());

        for comment in ["# mine", "# daily", "# checked", "model = 'gpt-6.2-sol'"] {
            assert!(saved.contains(comment), "{comment}\n{saved}");
        }

        let next = Preferences::load(home.path()).unwrap();
        assert_eq!(next.env.agents["sol"].note.cost, Cost::Low);
        assert_eq!(next.env.agents.len(), 2);
        assert_eq!(next.env.providers.len(), 2);
        assert_eq!(next.seconds(), 60);
    }
}

#[test]
fn saving_the_same_settings_leaves_the_file_itself_alone() {
    let home = home(POOLED);
    let file = home.path().join(FILE);
    let before = fs::metadata(&file).unwrap();
    let mut setup = Setup::open(home.path()).unwrap();
    setup.limit(120).unwrap();
    setup.limit(300).unwrap();
    setup.rate("codex-sol", Cost::Low).unwrap();
    setup
        .choose(Role::Planner, setup.planner().map(str::to_owned).as_deref())
        .unwrap();
    assert!(setup.changes().is_empty());
    assert!(!setup.save().unwrap());

    // Remembering unchanged defaults from a draft keeps the same promise.
    Preferences::load(home.path())
        .unwrap()
        .save_defaults(Conflicts::Refuse)
        .unwrap();
    let after = fs::metadata(&file).unwrap();
    assert_eq!(
        (before.ino(), before.ctime_nsec()),
        (after.ino(), after.ctime_nsec())
    );
    assert_eq!(read(home.path()), POOLED);
}

#[test]
fn a_changed_unusable_or_linked_file_is_never_replaced() {
    let home = home(EXAMPLE);
    let file = home.path().join(FILE);
    let mut stale = Setup::open(home.path()).unwrap();
    stale.limit(60).unwrap();
    let mut other = Preferences::load(home.path()).unwrap();
    other.choose(Role::Reviewer, None).unwrap();
    other.save_defaults(Conflicts::Refuse).unwrap();
    let kept = read(home.path());
    assert!(stale.text().is_err() && stale.save().is_err());
    assert_eq!(read(home.path()), kept);

    for (text, place) in [
        ("version = 1\n[codex]\nmodel = 'SECRET-MODEL'\n", "codex"),
        (
            "version = 1\nmax_elapsed_seconds = 'SECRET-LIMIT'\n",
            "line 2",
        ),
        ("version = 2\n", "version"),
        ("SECRET", "line 1"),
    ] {
        fs::write(&file, text).unwrap();
        assert!(!Setup::absent(home.path()).unwrap());
        let error = Setup::open(home.path()).err().unwrap().to_string();
        assert!(error.contains(place), "{error}");
        assert!(!error.contains("SECRET-"), "{error}");
        assert_eq!(read(home.path()), text);
    }

    // A dangling link is not an absent file.
    fs::remove_file(&file).unwrap();
    symlink(home.path().join("elsewhere"), &file).unwrap();
    assert!(!Setup::absent(home.path()).unwrap());
    assert!(Setup::open(home.path()).is_err());
    fs::remove_file(&file).unwrap();
    let created = first_use(home.path());
    symlink(home.path().join("elsewhere"), &file).unwrap();
    assert!(created.save().is_err());
    assert!(file.is_symlink() && !home.path().join("elsewhere").exists());
}

#[test]
fn the_limit_counts_the_exact_bytes_to_publish() {
    let start = format!("{EXAMPLE}\n#");
    let addition = {
        let home = home(&start);
        let mut setup = Setup::open(home.path()).unwrap();
        setup.add(codex("gpt-6.2-luna"), &BTreeMap::new()).unwrap();
        setup.text().unwrap().len() - start.len()
    };
    let room = 64 * 1024 - addition - start.len();
    assert_eq!("é".len(), 2, "characters are not bytes");
    let filler = |bytes: usize| format!("{}{}", "é".repeat(bytes / 2), "x".repeat(bytes % 2));

    for (extra, fits) in [(0, true), (1, false)] {
        let text = format!("{start}{}", filler(room + extra));
        let home = home(&text);
        let mut setup = Setup::open(home.path()).unwrap();
        setup.add(codex("gpt-6.2-luna"), &BTreeMap::new()).unwrap();

        if fits {
            assert_eq!(setup.text().unwrap().len(), 65_536);
            setup.save().unwrap();
            assert!(Setup::open(home.path()).is_ok());
            continue;
        }

        for error in [setup.text().err(), setup.save().err()] {
            assert!(error.unwrap().to_string().contains("65537 bytes"));
        }

        assert_eq!(read(home.path()), text);
    }
}

#[test]
fn names_are_readable_unused_and_never_borrowed_from_a_pinned_model() {
    let home = home("version = 1\nworker = 'codex-luna'\n");
    let mut setup = Setup::open(home.path()).unwrap();
    let pinned = BTreeMap::from([
        ("codex-sol".to_owned(), codex("another-model")),
        ("daily".to_owned(), codex("gpt-6.3-astra")),
    ]);

    for (model, name) in [
        ("gpt-6.2-sol", "codex-sol-2"),
        ("gpt-6.2-sol", "codex-sol-2"),
        ("gpt-7-sol", "codex-sol-3"),
        // The draft already calls this exact assignment by a name.
        ("gpt-6.3-astra", "daily"),
        // A worker without a profile must not acquire one by accident.
        ("gpt-6.2-luna", "codex-luna-2"),
        ("gpt-6", "codex"),
        ("GPT-6-CODEX", "codex-2"),
    ] {
        assert_eq!(setup.add(codex(model), &pinned).unwrap(), name, "{model}");
    }

    let opus = Profile {
        provider: Provider::Claude,
        model: "claude-opus-4-6".into(),
        options: Options::default(),
    };
    assert_eq!(setup.add(opus, &pinned).unwrap(), "claude-opus");

    for model in ["--flag", "", "two words"] {
        assert!(setup.add(codex(model), &pinned).is_err(), "{model}");
    }

    setup.choose(Role::Planner, Some("codex")).unwrap();
    setup.choose(Role::Reviewer, Some("codex")).unwrap();
    setup.rename("codex", "main").unwrap();
    assert_eq!(
        (setup.planner(), setup.reviewer()),
        (Some("main"), Some("main"))
    );

    for name in ["codex-2", "codex-luna", "Main", "", "scripted-sorted"] {
        assert!(setup.rename("main", name).is_err(), "{name}");
    }

    setup.save().unwrap();
    let mut saved = Setup::open(home.path()).unwrap();
    assert!(saved.rename("main", "other").is_err(), "drafts may use it");
}

#[test]
fn shared_edits_name_everything_they_reach() {
    let home = home(POOLED);
    let mut setup = Setup::open(home.path()).unwrap();
    let mut profile = setup.profile("codex-sol").unwrap().clone();
    profile.model = "gpt-7-sol".into();
    setup.reassign("codex-sol", profile).unwrap();
    setup
        .install(Provider::Codex, "/opt/new/codex", "0.180.0")
        .unwrap();
    setup.limit(60).unwrap();
    let text = setup.changes().join("\n");

    for part in [
        "Codex CLI · 0.179.0 at codex → 0.180.0 at /opt/new/codex",
        "codex-sol (planner, campaign worker, pool research)",
        "codex-sol · Codex · gpt-6.2-sol → Codex · gpt-7-sol · cost unknown",
        "Also affects planner, campaign worker, pool research",
        "Also limits every campaign",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }

    // A pool cannot hold one assignment twice, however it came about.
    let twin = setup.profile("codex-astra").unwrap().clone();
    let error = setup.reassign("codex-sol", twin).unwrap_err().to_string();
    assert!(error.contains("same assignment"), "{error}");
}

#[test]
fn a_new_pool_becomes_active_and_the_others_stay() {
    let home = home(POOLED);
    let mut setup = Setup::open(home.path()).unwrap();
    assert_eq!(setup.active_pool(), Some("research"));
    let pool = |agents: &[&str]| Pool {
        agents: agents.iter().map(|&a| a.into()).collect(),
        max_parallel: 1,
    };
    assert!(setup.activate("quick", pool(&["absent"])).is_err());
    assert!(setup.activate("Quick", pool(&["codex-sol"])).is_err());
    assert_eq!(setup.pools().len(), 1);
    setup.activate("quick", pool(&["codex-sol"])).unwrap();
    setup.save().unwrap();
    let next = Preferences::load(home.path()).unwrap();
    assert_eq!(next.env.pools.len(), 2);
    assert_eq!(next.selected.pool().unwrap().0, "quick");
}

#[test]
fn discovery_lists_real_files_in_path_order_and_runs_none() {
    let root = bare();
    let dir = |name: &str| root.path().join(name);
    let first = program(&dir("a"), "codex");
    let second = program(&dir("b"), "codex");
    let claude = program(&dir("b"), "claude");
    fs::create_dir_all(dir("c")).unwrap();
    symlink(&first, dir("c").join("codex")).unwrap();
    fs::write(dir("c").join("claude"), "not executable").unwrap();
    let path = std::env::join_paths([dir("a"), dir("missing"), dir("b"), dir("c")]).unwrap();

    let text = |file: &Path| file.to_str().unwrap().to_owned();
    assert_eq!(
        Setup::discover(&path).unwrap(),
        [
            (Provider::Codex, text(&first)),
            (Provider::Codex, text(&second)),
            (Provider::Claude, text(&claude)),
        ]
    );
    assert!(Setup::discover(OsStr::new("relative")).is_err());

    // A lost installation is reported. Another on PATH is not a substitute.
    let mut setup = Setup::open(&dir("home")).unwrap();
    assert_eq!(setup.status(Provider::Codex, &path), Status::Unconfigured);
    setup
        .install(Provider::Codex, &text(&first), "0.179.0")
        .unwrap();
    let name = setup.add(codex("gpt-6.2-sol"), &BTreeMap::new()).unwrap();
    setup.choose(Role::Planner, Some(&name)).unwrap();
    assert_eq!(setup.usable(&path), [name]);
    assert_eq!(setup.blocker(&path), None);
    assert!(setup.blocker(OsStr::new("relative")).is_some());
    fs::remove_file(&first).unwrap();
    assert_eq!(
        setup.status(Provider::Codex, &path),
        Status::Missing {
            executable: text(&first)
        }
    );
    assert!(setup.usable(&path).is_empty());
    let blocker = setup.blocker(&OsString::from(&path)).unwrap();
    assert!(blocker.contains("unavailable"), "{blocker}");

    for (provider, version) in [
        (Provider::Codex, "codex-cli 0.179.0"),
        (Provider::Codex, ""),
        (Provider::Claude, "2.1.352"),
    ] {
        let error = setup.install(provider, "/opt/cli", version).unwrap_err();
        assert!(error.to_string().contains("number alone"), "{error}");
    }
}
