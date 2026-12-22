//! An unusable default stops the commands that need it and no others.

use super::*;
use std::os::unix::fs::symlink;

const ID: &str = "run-0123456789abcdef0123456789abcdef";
const REMEDY: &str = "--environment FILE";
const RESTORE: &str = "original private home";

/// Checks every command that needs the default, then those that must not.
fn unusable(lab: &Lab, configure: impl Fn(&mut Command), location: &str, remedy: &str) {
    let before = lab.entries();

    let command = |args: &[&str]| {
        let mut cmd = lab.cmd("project", args);
        configure(&mut cmd);
        cmd
    };

    for args in [
        &["plan", "ordered"][..],
        &["plan", "ordered", "--json"],
        &["validate"],
        &["run", "ordered", "--out", "result", "--foreground"],
        &["run", "ordered", "--out", "result", "--detach"],
        &["run", "ordered", "--out", "result", "--allow-codex"],
        &["preflight", "claude"],
        &["resume", "--allow-provider", "codex", ID],
        &["resume", "--trust-local", "--allow-provider", "codex", ID],
    ] {
        let error = refused(&mut command(args), 1);
        assert!(
            error.contains(location) && error.contains(remedy),
            "{location}: {error}"
        );
        assert_eq!(error.contains(REMEDY), remedy == REMEDY, "{error}");
        assert!(!error.contains(PRIVATE), "{error}");
    }

    let explicit = [
        "plan",
        "ordered",
        "--json",
        "--environment",
        "operator.toml",
    ];
    assert_eq!(ceiling(&plan(&mut command(&explicit))), ("explicit", 270));
    assert_eq!(lab.entries(), before);
}

#[test]
fn an_invalid_default_is_reported_and_never_replaced() {
    let lab = Lab::new();
    let file = lab.private("home/.tho", "");

    for settings in [
        "".to_owned(),
        format!("version = 1\nworker = {PRIVATE}"),
        format!("version = 1\n# {PRIVATE}\nmax_elapsed_seconds = '{PRIVATE}'"),
        "version = 2".into(),
        limits(301),
        "version = 1\nmax_elapsed_seconds = -1".into(),
        limits(0),
        "version = 1\nworker = 'codex'".into(),
        "version = 1\nprofile = 'default'".into(),
        format!("version = 1\n{}", "#".repeat(65 * 1024)),
    ] {
        fs::write(&file, settings).unwrap();
        unusable(&lab, |_| {}, "environment.toml", REMEDY);
    }

    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();

    // A privileged user can still read the file, so the case cannot arise.
    if fs::File::open(&file).is_err() {
        unusable(&lab, |_| {}, "environment.toml", REMEDY);
    }
}

#[test]
fn links_and_directories_never_stand_in_for_the_default() {
    let lab = Lab::new();
    let file = lab.private("home/.tho", "");
    let target = lab.path("target.toml");
    fs::write(&target, limits(280)).unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&target, &file).unwrap();
    unusable(&lab, |_| {}, "environment.toml", REMEDY);
    // A dangling link is a mistake to report, not an absent file.
    fs::remove_file(&target).unwrap();
    unusable(&lab, |_| {}, "environment.toml", REMEDY);
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    unusable(&lab, |_| {}, "environment.toml", REMEDY);
}

#[test]
fn an_unsafe_private_home_is_reported_and_never_replaced() {
    let lab = Lab::new();
    lab.private("home/.tho", &limits(250));
    let closed = lab.private("closed", &limits(260));
    let closed = closed.parent().unwrap();
    symlink(closed, lab.path("link")).unwrap();
    symlink("nowhere", lab.path("dangling")).unwrap();
    fs::write(lab.path("file"), "").unwrap();
    lab.private("open", &limits(260));
    fs::set_permissions(lab.path("open"), fs::Permissions::from_mode(0o755)).unwrap();
    lab.private("readonly", &limits(260));
    fs::set_permissions(lab.path("readonly"), fs::Permissions::from_mode(0o500)).unwrap();

    for name in ["link", "dangling", "file", "open", "readonly", "file/below"] {
        unusable(
            &lab,
            |cmd| {
                cmd.env("THO_HOME", lab.path(name));
            },
            name,
            RESTORE,
        );
    }

    fs::set_permissions(lab.path("readonly"), fs::Permissions::from_mode(0o700)).unwrap();

    for relative in ["", "closed"] {
        unusable(
            &lab,
            |cmd| {
                cmd.env("THO_HOME", relative);
            },
            "absolute path",
            RESTORE,
        );
    }

    unusable(
        &lab,
        |cmd| {
            cmd.env_remove("HOME");
        },
        "set HOME or THO_HOME",
        RESTORE,
    );
}

#[test]
fn trailing_separators_and_dots_preserve_the_home_entry() {
    let lab = Lab::new();
    lab.private("parent/closed", &limits(260));
    symlink("parent", lab.path("alias")).unwrap();
    symlink("parent/closed", lab.path("link")).unwrap();
    symlink("nowhere", lab.path("dangling")).unwrap();
    let before = lab.entries();

    for suffix in ["/", "/.", "//./"] {
        let command = |name: &str| {
            let mut cmd = lab.cmd("project", &["plan", "ordered", "--json"]);
            cmd.env("THO_HOME", lab.path(&format!("{name}{suffix}")));
            cmd
        };

        for name in ["parent/closed", "alias/closed"] {
            assert_eq!(ceiling(&plan(&mut command(name))), ("home", 260));
        }

        assert_eq!(ceiling(&plan(&mut command("missing"))), ("built-in", 300));

        for name in ["dangling", "link"] {
            let error = refused(&mut command(name), 1);
            assert!(error.contains(name) && error.contains(RESTORE), "{error}");
        }
    }

    assert_eq!(lab.entries(), before);
}

#[test]
fn an_explicit_worker_file_cannot_bypass_a_linked_run_history() {
    let lab = Lab::new();
    lab.research();
    lab.private("closed", &limits(260));
    symlink("closed", lab.path("link")).unwrap();
    symlink("nowhere", lab.path("dangling")).unwrap();
    fs::write(lab.path("research/operator.toml"), lab.codex()).unwrap();
    let selection = ["quoting", "--environment", "operator.toml"];
    let reviewed = lab.plan("research", &selection);
    let id = reviewed["plan_id"].as_str().unwrap();
    let before = lab.entries();

    for mode in ["--foreground", "--detach"] {
        let args = [
            &["run"][..],
            &selection,
            &[
                "--approve-plan",
                id,
                "--allow-provider",
                "codex",
                "--out",
                "result",
                mode,
            ],
        ]
        .concat();

        for name in ["link/.", "dangling/"] {
            let mut run = lab.cmd("research", &args);
            let error = refused(run.env("THO_HOME", lab.path(name)), 1);
            assert!(
                error.contains(RESTORE) && !error.contains(REMEDY),
                "{error}"
            );
        }
    }

    // A worker launch, daemon startup or accepted run leaves a new entry.
    assert_eq!(lab.entries(), before);
}

#[test]
fn a_grant_needs_a_matching_worker_from_the_selected_source() {
    let lab = Lab::new();
    lab.research();
    lab.assignment();
    let codex = lab.codex();
    let submit = |campaign| ["run", campaign, "--out", "result", "--detach"];
    let ordered = [&submit("ordered")[..], &["--allow-provider", "codex"]].concat();
    let resumed = ["resume", "--allow-provider", "codex", ID];
    let both = ["resume", "--trust-local", "--allow-provider", "codex", ID];
    let grants = [&ordered[..], &resumed, &both];

    // With no settings at all the remedy is an argument or a new file.
    for args in [&grants[..], &[&["preflight", "claude"]]].concat() {
        let error = refused(&mut lab.cmd("project", args), 2);
        assert!(error.contains("environment.toml") && error.contains(REMEDY));
    }

    let error = refused(&mut lab.cmd("project", &["plan", "ordered"]), 1);
    assert!(error.contains("environment.toml") && error.contains(REMEDY));
    let error = refused(&mut lab.cmd("research", &["plan", "quoting"]), 1);
    assert!(error.contains("environment.toml") && error.contains(REMEDY));
    let file = lab.private("home/.tho", &limits(300));

    for settings in [
        limits(300),
        "version = 1\nworker = 'scripted-ordered'".into(),
    ] {
        fs::write(&file, settings).unwrap();

        for args in grants {
            let error = refused(&mut lab.cmd("project", args), 1);
            assert!(error.contains("matching Codex environment"), "{error}");
        }
    }

    fs::write(&file, codex).unwrap();
    let before = lab.entries();
    // Configuring a worker grants nothing. Neither does approving a plan.
    let preview = lab.plan("research", &["quoting"]);
    let id = preview["plan_id"].as_str().unwrap();
    let quoting = submit("quoting");

    for flags in [
        &[][..],
        &["--approve-plan", id],
        &["--allow-provider", "codex"],
        &["--allow-codex"],
        &["--approve-plan", id, "--allow-codex"],
        &["--approve-plan", id, "--allow-provider", "claude"],
    ] {
        refused(&mut lab.cmd("research", &[&quoting[..], flags].concat()), 2);
    }

    let other = [&submit("ordered")[..], &["--allow-provider", "claude"]].concat();
    let error = refused(&mut lab.cmd("project", &other), 1);
    assert!(error.contains("matching Claude"), "{error}");
    assert_eq!(lab.entries(), before);
}

#[test]
fn a_default_never_decides_whether_a_submission_is_a_file() {
    let lab = Lab::new();
    fs::write(lab.path("project/ordered"), "{}").unwrap();
    let file = lab.private("home/.tho", &lab.codex());
    let before = lab.entries();

    for settings in [lab.codex(), "not toml".into()] {
        fs::write(&file, settings).unwrap();

        for flags in [&[][..], &["--allow-provider", "codex"], &["--allow-codex"]] {
            let run = [&["run", "ordered", "--out", "result"], flags].concat();
            let error = refused(&mut lab.cmd("project", &run), 2);
            assert!(error.contains("ambiguous submission"), "{error}");
        }

        for (name, grant) in [
            ("./ordered", &["--allow-provider", "codex"][..]),
            ("source/proposal.json", &["--allow-codex"]),
        ] {
            let run = [&["run", name, "--out", "result"], grant].concat();
            let error = refused(&mut lab.cmd("project", &run), 2);
            assert!(
                error.contains("provider grants require a campaign"),
                "{error}"
            );
        }

        // A path resumes locally, so a grant must not replace local trust.
        for flags in [
            &["--allow-provider", "codex"][..],
            &["--allow-codex"],
            &["--trust-local", "--allow-provider", "codex"],
        ] {
            let resume = [&["resume"], flags, &["./result"]].concat();
            let error = refused(&mut lab.cmd("project", &resume), 2);
            assert!(error.contains("managed run ID"), "{error}");
        }
    }

    assert_eq!(lab.entries(), before);
}
