//! Run readiness checks with a private login context and no real PATH.
use std::{
    env, fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};

use super::*;
use crate::experiment::{
    definition::agents::{Roles, Selection},
    desktop::{Desktop, Request, SetupNeed},
};

const CATALOGUE: &str = include_str!("../../../../examples/planning/perspectives-92/agents.toml");
const SOL: &str = "gpt-6.2-sol";

fn program(dir: &Path, name: &str) -> String {
    fs::create_dir_all(dir).unwrap();
    let file = dir.join(name);
    fs::write(&file, "metadata only").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    file.to_str().unwrap().to_owned()
}

fn edit(source: &AgentSettings) -> Edit {
    Edit {
        provider: Provider::Codex,
        installations: BTreeMap::new(),
        model: String::new(),
        defaults: source.defaults.clone(),
    }
}

fn first(file: &str) -> Edit {
    let installation = InstallationEdit {
        program: Some(Program {
            executable: file.into(),
            version: "0.179.0".into(),
        }),
        probe: None,
    };
    Edit {
        provider: Provider::Codex,
        installations: BTreeMap::from([(Provider::Codex, installation)]),
        model: SOL.into(),
        defaults: Defaults::default(),
    }
}

#[test]
fn validate_each_field_without_running_an_executable_or_creating_a_home() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let file = program(dir, "codex");
    let home = dir.join("state");
    let source = AgentSettings::at(&home, dir.into()).unwrap();

    for (path, version, model, field) in [
        ("codex", "0.179.0", SOL, Field::Executable),
        (&file, "invalid", SOL, Field::Version),
        (&file, "0.179.0", "invalid model", Field::Model),
        (&file, "0.179.0", "", Field::Model),
    ] {
        let mut edit = first(path);
        let installation = edit.installations.get_mut(&Provider::Codex).unwrap();
        installation.program.as_mut().unwrap().version = version.into();
        edit.model = model.into();
        assert_eq!(source.prepare(&edit).unwrap_err().field, field);
    }

    assert!(!home.exists());
}

#[test]
fn settings_and_requests_share_the_private_catalogue() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().canonicalize().unwrap();

    // Launch readiness captures HOME. Do not depend on developer accounts
    // or mutate process-wide environment variables in concurrent tests.
    if env::var_os("THO_TEST_SETTINGS").is_none() {
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "experiment::desktop::settings::tests::settings_and_requests_share_the_private_catalogue",
            ])
            .env_clear()
            .env("THO_TEST_SETTINGS", "1")
            .env("HOME", &dir)
            .env("PATH", &dir)
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let bin = dir.join("bin");
    let file = program(&bin, "codex");
    program(&bin, "claude");
    first_save_and_draft_override(&dir.join("first"), &bin, &file);
    preserved_settings(&dir.join("pool"), &bin);
    concurrent_writers(&dir.join("conflict"), &bin, &file);
    busy_writer(&dir.join("busy"), &bin);
    automatic_planner(&dir.join("automatic"), &bin);
    repair_programs(&dir.join("moved"), &bin);
    repair_reviewer(&dir.join("reviewer"), &bin, &file);
    replacement_requires_selection(&dir.join("repair"), &bin);
}

fn first_save_and_draft_override(home: &Path, bin: &Path, file: &str) {
    let mut desktop = Desktop::at(home.into()).unwrap();
    desktop.edit("Keep 25 µs?").unwrap();
    let draft = desktop.cursor.as_ref().unwrap().draft_id().to_owned();
    let db = desktop.drafts.history().unwrap().unwrap();
    let selected = Selection {
        roles: Roles {
            planner: Some("codex-sol".into()),
            ..Roles::default()
        },
        agents: BTreeMap::from([(
            "codex-sol".into(),
            Profile {
                provider: Adapter::Codex,
                model: "offline-planner".into(),
                options: Default::default(),
            },
        )]),
        ..Selection::default()
    };
    Stored::write(&db, &draft, &selected).unwrap();
    let previous = Stored::read(&db, &draft).unwrap();
    let source = AgentSettings::at(home, bin.into()).unwrap();
    assert_eq!(source.providers[0].affected, ["codex-sol (this draft)"]);
    let change = source.prepare(&first(file)).unwrap();
    assert_eq!(change.defaults.planner.as_deref(), Some("codex-sol-2"));
    assert_eq!(change.defaults.reviewer, None);
    assert!(change.save().unwrap());
    assert_eq!(Stored::read(&db, &draft).unwrap(), previous);
    assert_eq!(desktop.text(), "Keep 25 µs?");

    let Request::Offer(offer) = desktop.request().unwrap() else {
        panic!("expected a current offer");
    };
    assert_eq!(offer.planner.profile, "codex-sol");
    assert!(offer.planner.assignment.contains("offline-planner"));
    desktop.withdraw();
    assert!(desktop.start(&offer.id, &false.into()).is_err());
    assert!(desktop.reading().is_none());
    assert!(!home.join("daemon.sock").exists());
    fs::remove_file(file).unwrap();
    assert!(matches!(
        desktop.request(),
        Ok(Request::Setup(SetupNeed::Repair(_)))
    ));
    program(bin, "codex");
}

fn catalogue(home: &Path, bin: &Path, text: &str) -> AgentSettings {
    fs::create_dir(home).unwrap();
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(home.join("environment.toml"), text).unwrap();
    AgentSettings::at(home, bin.into()).unwrap()
}

fn preserved_settings(home: &Path, bin: &Path) {
    let text = CATALOGUE.replace("planner = \"codex-sol\"\n", "");
    let source = catalogue(home, bin, &text);
    assert_eq!(source.defaults.planner.as_deref(), Some("codex-sol"));
    let mut edit = edit(&source);
    let path = home.join("environment.toml");
    let before = fs::metadata(&path).unwrap();
    assert!(!source.prepare(&edit).unwrap().save().unwrap());

    let after = fs::metadata(&path).unwrap();
    assert_eq!(before.ino(), after.ino());
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);

    let other = program(bin, "custom codex");
    edit.installations = first(&other).installations;
    edit.model = SOL.into();
    let change = source.prepare(&edit).unwrap();
    assert_eq!(change.profiles, source.profiles);
    let lines = change.changes.join("\n");
    assert!(lines.contains("codex-sol (planner, campaign worker, pool research)"));
    assert!(lines.contains("codex-astra (pool research)"));
    assert!(change.save().unwrap());
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        text.replace(
            "executable = \"codex\"",
            &format!("executable = \"{other}\"")
        )
    );
}

fn concurrent_writers(home: &Path, bin: &Path, file: &str) {
    let source = AgentSettings::at(home, bin.into()).unwrap();
    let pending = source.prepare(&first(file)).unwrap();
    let other = catalogue(home, bin, CATALOGUE);
    let path = home.join("environment.toml");
    let Err(SaveError::Conflict(rows)) = pending.save() else {
        panic!("another creator must win");
    };
    assert!(rows.iter().any(|r| r.setting == "Methodology reviewer"
        && r.edit == "Follow planner"
        && r.disk == "claude-fable"));
    assert_eq!(fs::read_to_string(&path).unwrap(), CATALOGUE);
    let unchanged = other.prepare(&edit(&other)).unwrap();
    fs::write(&path, format!("{CATALOGUE}# new comment\n")).unwrap();
    assert!(matches!(unchanged.save(), Err(SaveError::Conflict(_))));
    fs::remove_file(&path).unwrap();
    assert!(matches!(unchanged.save(), Err(SaveError::Conflict(_))));
    assert!(!path.exists());
    symlink("absent", &path).unwrap();
    assert!(matches!(unchanged.save(), Err(SaveError::Unavailable(_))));
    assert!(path.is_symlink());
}

fn busy_writer(home: &Path, bin: &Path) {
    let source = catalogue(home, bin, CATALOGUE);
    let mut edit = edit(&source);
    let unchanged = source.prepare(&edit).unwrap();
    edit.defaults.reviewer = None;
    let change = source.prepare(&edit).unwrap();
    let file = home.join("environment.toml");

    thread::scope(|scope| {
        // Drop the fixture lock before joining even if a blocking save
        // regresses and the bounded receive fails.
        let lock = fs::File::open(&file).unwrap();
        lock.try_lock().unwrap();
        let (send, receive) = mpsc::channel();
        let pending = &change;
        scope.spawn(move || send.send((unchanged.save(), pending.save())).unwrap());
        let (noop, result) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!noop.unwrap());
        assert!(matches!(result, Err(SaveError::Busy)), "{result:?}");
        assert_eq!(fs::read_dir(home).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(&file).unwrap(), CATALOGUE);
    });

    assert_eq!(fs::read_to_string(&file).unwrap(), CATALOGUE);
    assert!(change.save().unwrap());
    assert_eq!(Setup::open(home).unwrap().reviewer(), None);
}

fn automatic_planner(home: &Path, bin: &Path) {
    let text = CATALOGUE
        .split("[agents.codex-astra]")
        .next()
        .unwrap()
        .replace("worker = \"codex-sol\"\n", "");
    let missing = bin.join("removed");
    let damaged = text.replace(
        "executable = \"codex\"",
        &format!("executable = {missing:?}"),
    );
    let before = catalogue(home, bin, &damaged);
    assert!(before.defaults.planner.is_none());
    let mut repair = edit(&before);
    repair.installations = first(bin.join("codex").to_str().unwrap()).installations;
    let restored = before.prepare(&repair).unwrap();
    assert_eq!(restored.defaults.planner.as_deref(), Some("codex-sol"));
    assert!(restored.save().unwrap());
    let saved = fs::read_to_string(home.join("environment.toml")).unwrap();
    assert!(!saved.contains("[roles]"));
    let source = AgentSettings::at(home, bin.into()).unwrap();
    let mut edit = edit(&source);
    assert_eq!(edit.defaults.planner.as_deref(), Some("codex-sol"));
    assert!(!source.prepare(&edit).unwrap().save().unwrap());
    edit.model = "offline-planner".into();
    let change = source.prepare(&edit).unwrap();
    assert_eq!(change.defaults.planner, edit.defaults.planner);
    assert!(change.save().unwrap());
    let reopened = AgentSettings::at(home, bin.into()).unwrap();
    assert_eq!(reopened.profiles.len(), 2);
    assert_eq!(reopened.defaults, edit.defaults);
}

fn repair_programs(home: &Path, bin: &Path) {
    let old = bin.join("missing");

    let paths = |dir: &Path| {
        CATALOGUE.replace(
            "executable = \"",
            &format!("executable = \"{}/", dir.display()),
        )
    };

    let source = catalogue(home, bin, &paths(&old));
    let mut change = edit(&source);

    for cli in &source.providers {
        let mut tool = cli.initial();
        assert!(cli.missing);
        tool.executable.clone_from(&cli.detected[0]);
        change
            .installations
            .entry(cli.provider)
            .or_default()
            .program = Some(tool);
    }

    let checked = source.prepare(&change).unwrap();
    assert_eq!(checked.defaults, source.defaults);
    assert!(checked.save().unwrap());
    assert_eq!(
        fs::read_to_string(home.join("environment.toml")).unwrap(),
        paths(bin)
    );
}

fn repair_reviewer(home: &Path, bin: &Path, file: &str) {
    let text = "version = 1\n[roles]\nmethodology_reviewer = 'retired' # pinned\n";
    let source = catalogue(home, bin, text);
    let mut edit = first(file);
    edit.defaults = source.defaults.clone();
    let blocked = source.prepare(&edit).unwrap();
    assert!(blocked.blocker().unwrap().contains("retired"));
    assert_eq!(blocked.profiles[0].0, "codex-sol");
    assert!(matches!(blocked.save(), Err(SaveError::Unavailable(_))));
    assert_eq!(
        fs::read_to_string(home.join("environment.toml")).unwrap(),
        text
    );
    edit.defaults.reviewer = Some(blocked.profiles[0].0.clone());
    assert!(source.prepare(&edit).unwrap().save().unwrap());
    let repaired = AgentSettings::at(home, bin.into()).unwrap();
    assert_eq!(repaired.defaults.reviewer.as_deref(), Some("codex-sol"));
}

fn replacement_requires_selection(home: &Path, bin: &Path) {
    let other = bin.join("other");
    program(&other, "codex");
    let path = env::join_paths([bin, &other]).unwrap();
    catalogue(home, bin, CATALOGUE);
    let source = AgentSettings::at(home, path).unwrap();
    let mut edit = edit(&source);
    edit.defaults.reviewer = None;
    let (cli, identity) = source
        .setup
        .declared(Adapter::Codex)
        .unwrap()
        .resolve(&source.path)
        .unwrap();
    edit.installations.entry(Provider::Codex).or_default().probe = Some(VersionRead {
        program: (cli.executable.clone(), identity),
        number: cli.cli_version,
    });
    let checked = source.prepare(&edit).unwrap();
    fs::write(&cli.executable, "new installation").unwrap();
    assert!(matches!(checked.save(), Err(SaveError::Unavailable(_))));
    assert_eq!(source.prepare(&edit).unwrap_err().field, Field::Version);

    // Manual entry accepts the selected file but never a different PATH hit.
    edit.installations.clear();
    let pending = source.prepare(&edit).unwrap();
    fs::remove_file(bin.join("codex")).unwrap();
    assert!(matches!(pending.save(), Err(SaveError::Unavailable(_))));
    assert_eq!(source.prepare(&edit).unwrap_err().field, Field::Executable);
    assert_eq!(
        fs::read_to_string(home.join("environment.toml")).unwrap(),
        CATALOGUE
    );
}
