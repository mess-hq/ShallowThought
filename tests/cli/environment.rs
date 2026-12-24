//! Operator settings come from one file, chosen without starting anything.
//! Every private home here is temporary and set on the child process alone.

#[path = "environment/refusals.rs"]
mod refusals;

use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

const RESEARCH: &str = include_str!("../../examples/research-follow-up/quoting.toml");
const PRIVATE: &str = "private-marker";

struct Lab(tempfile::TempDir);

impl Lab {
    /// A starter project beside an empty home. Its PATH holds no tools.
    fn new() -> Self {
        let lab = Self(tempfile::tempdir().unwrap());

        for name in ["home", "project", "tools"] {
            fs::create_dir(lab.path(name)).unwrap();
        }

        lab.ok("project", &["init"]);
        lab
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn cmd(&self, dir: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tho"));
        cmd.args(args)
            .current_dir(self.path(dir))
            .env_clear()
            .env("HOME", self.path("home"))
            .env("PATH", self.path("tools"));
        cmd
    }

    fn ok(&self, dir: &str, args: &[&str]) -> String {
        success(&mut self.cmd(dir, args))
    }

    fn plan(&self, dir: &str, args: &[&str]) -> Value {
        plan(&mut self.cmd(dir, &[&["plan"], args, &["--json"]].concat()))
    }

    /// Creates `name` as a closed directory containing `settings`.
    fn private(&self, name: &str, settings: &str) -> PathBuf {
        let dir = self.path(name);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.join("environment.toml"), settings).unwrap();
        dir.join("environment.toml")
    }

    /// An investigation that needs a provider, unrelated to the starter.
    fn research(&self) {
        let project = investigation::project();
        fs::write(project.path().join("quoting.toml"), RESEARCH).unwrap();
        fs::rename(project.keep(), self.path("research")).unwrap();
    }

    /// An assignment that needs a worker, in the starter project.
    fn assignment(&self) {
        let task = "version = 1\nevaluator = 'dedup'\n[assignment]\nquestion = 'Order?'\nrevision = '0123456789abcdef0123456789abcdef01234567'\noutput = 'candidate.go'";
        fs::write(self.path("project/ordered.toml"), task).unwrap();
    }

    /// Settings whose worker leaves a mark if anything ever launches it.
    fn codex(&self) -> String {
        let double = self.path("double");
        let script = format!("#!/bin/sh\necho > '{}'\n", self.path("launched").display());
        fs::write(&double, script).unwrap();
        fs::set_permissions(&double, fs::Permissions::from_mode(0o700)).unwrap();
        format!(
            "version = 1\nmax_elapsed_seconds = 300\nworker = 'codex'\n[providers.codex]\nexecutable = '{}'\ncli_version = '0.179.0'\nsandbox = 'read-only'\n[agents.codex]\nprovider = 'codex'\nmodel = 'offline-double'\n",
            double.display()
        )
    }

    fn entries(&self) -> Vec<PathBuf> {
        fn visit(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();

                if path.symlink_metadata().unwrap().is_dir() {
                    visit(&path, found);
                }

                found.push(path);
            }
        }

        let mut found = Vec::new();
        visit(self.0.path(), &mut found);
        found.sort();
        found
    }
}

fn success(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

fn plan(cmd: &mut Command) -> Value {
    serde_json::from_str(&success(cmd)).unwrap()
}

fn refused(cmd: &mut Command, code: i32) -> String {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{cmd:?}: {output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn sha256(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn limits(seconds: u64) -> String {
    format!("version = 1\nmax_elapsed_seconds = {seconds}\n")
}

fn ceiling(plan: &Value) -> (&str, u64) {
    (
        plan["environment_source"].as_str().unwrap(),
        plan["effective"]["max_elapsed_seconds"].as_u64().unwrap(),
    )
}

#[test]
fn unrelated_projects_share_one_default_and_keep_their_plan_identity() {
    let lab = Lab::new();
    lab.research();
    let settings = lab.codex();
    let file = lab.private("home/.tho", &settings);
    let explicit = file.to_str().unwrap();
    let before = lab.entries();

    for (dir, campaign) in [("project", "ordered"), ("research", "quoting")] {
        let implicit = lab.plan(dir, &[campaign]);
        let mut chosen = lab.plan(dir, &[campaign, "--environment", explicit]);
        assert_eq!(ceiling(&implicit), ("home", 300));
        assert_eq!(ceiling(&chosen), ("explicit", 300));
        assert_eq!(implicit["sources"]["environment_sha256"], sha256(&settings));
        // The label is the only difference, so identity, digests, limits
        // and authorization cannot depend on how a file was selected.
        chosen["environment_source"] = json!("home");
        assert_eq!(implicit, chosen);
        assert!(
            !implicit
                .to_string()
                .contains(lab.0.path().to_str().unwrap())
        );

        let line = |source: &str| format!("Environment  {source} {:?}", canonical(&file));
        let text = lab.ok(dir, &["plan", campaign]);
        assert!(text.contains(&line("home")), "{text}");
        assert!(lab.ok(dir, &["validate"]).contains(&line("home")));
        let text = lab.ok(dir, &["plan", campaign, "--environment", explicit]);
        assert!(text.contains("Environment  explicit "), "{text}");
    }

    assert_eq!(lab.entries(), before);
}

// macOS reaches temporary directories through a link. Lookup resolves it.
fn canonical(file: &Path) -> PathBuf {
    file.canonicalize().unwrap()
}

#[test]
fn an_explicit_file_replaces_the_default_without_merging_or_reading_it() {
    let lab = Lab::new();
    lab.research();
    lab.private("home/.tho", &lab.codex());
    fs::write(lab.path("limits.toml"), limits(290)).unwrap();

    // Relative to the caller, not to the project or the private home.
    let override_with = |args: &[&str]| {
        lab.cmd(
            "research",
            &[args, &["--environment", "../limits.toml"]].concat(),
        )
    };

    let error = refused(&mut override_with(&["plan", "quoting"]), 1);
    assert!(
        error.contains("requires an eligible Codex or Claude Code environment"),
        "{error}"
    );
    let grant = [
        "run",
        "quoting",
        "--out",
        "result",
        "--allow-provider",
        "codex",
    ];
    let error = refused(&mut override_with(&grant), 1);
    assert!(error.contains("matching Codex environment"), "{error}");
    let ordered = [
        "plan",
        "ordered",
        "--json",
        "--environment",
        "../limits.toml",
    ];
    assert_eq!(
        ceiling(&plan(&mut lab.cmd("project", &ordered))),
        ("explicit", 290)
    );
    fs::write(lab.path("home/.tho/environment.toml"), "not toml").unwrap();
    assert_eq!(
        ceiling(&plan(&mut lab.cmd("project", &ordered))),
        ("explicit", 290)
    );
    // An explicit file never consults the home, however unusable that is.
    assert_eq!(
        ceiling(&plan(lab.cmd("project", &ordered).env_remove("HOME"))),
        ("explicit", 290)
    );
    assert_eq!(
        ceiling(&plan(
            lab.cmd("project", &ordered).env("THO_HOME", "relative")
        )),
        ("explicit", 290)
    );
    fs::remove_file(lab.path("home/.tho/environment.toml")).unwrap();
    fs::remove_file(lab.path("limits.toml")).unwrap();
    let error = refused(&mut lab.cmd("project", &ordered), 1);
    assert!(error.contains("limits.toml"), "{error}");
    assert!(!lab.path("launched").exists());
}

#[test]
fn only_the_selected_private_home_supplies_a_default() {
    let lab = Lab::new();
    let real = lab.private("home/.tho", &limits(250));
    let isolated = lab.private("isolated", &limits(260));

    // None of these belongs to the operator's private home.
    for (seconds, name) in [
        (270, "project/environment.toml"),
        (271, "project/env.toml"),
        (272, "environment.toml"),
        (273, "home/environment.toml"),
        (274, "home/.tho/env.toml"),
    ] {
        fs::write(lab.path(name), limits(seconds)).unwrap();
    }

    lab.private("project/.tho", &limits(275));

    let selected = |home: Option<&Path>| {
        let mut cmd = lab.cmd("project", &["plan", "ordered", "--json"]);

        if let Some(home) = home {
            cmd.env("THO_HOME", home);
        }

        plan(&mut cmd)
    };

    let before = lab.entries();
    assert_eq!(ceiling(&selected(None)), ("home", 250));
    assert_eq!(ceiling(&selected(isolated.parent())), ("home", 260));
    assert_eq!(
        ceiling(&selected(Some(&lab.path("missing")))),
        ("built-in", 300)
    );
    assert_eq!(lab.entries(), before);
    fs::remove_file(&isolated).unwrap();
    assert_eq!(ceiling(&selected(isolated.parent())), ("built-in", 300));
    let text = success(
        lab.cmd("project", &["plan", "ordered"])
            .env("THO_HOME", isolated.parent().unwrap()),
    );
    assert!(text.contains("Environment  built-in defaults"), "{text}");
    fs::remove_file(real).unwrap();
    assert_eq!(ceiling(&selected(None)), ("built-in", 300));
    fs::remove_dir_all(lab.path("home")).unwrap();
    assert_eq!(ceiling(&selected(None)), ("built-in", 300));
    assert!(!lab.path("home").exists());
}

#[test]
fn effective_edits_to_the_default_void_an_approval_but_comments_do_not() {
    let lab = Lab::new();
    lab.research();
    let campaign = lab.path("research/quoting.toml");
    fs::write(
        &campaign,
        RESEARCH.replace("budget_seconds = 300", "budget_seconds = 200"),
    )
    .unwrap();
    let settings = lab.codex();
    let file = lab.private("home/.tho", &settings);
    let reviewed = lab.plan("research", &["quoting"]);
    let id = reviewed["plan_id"].as_str().unwrap();
    let submit = [
        "run",
        "quoting",
        "--approve-plan",
        id,
        "--allow-provider",
        "codex",
        "--out",
        "result",
        "--detach",
    ];

    for edited in [
        settings.replace("offline-double", "another-model"),
        settings.replace("300", "299"),
        settings.replace("0.179.0", "0.180.0"),
    ] {
        fs::write(&file, edited).unwrap();
        assert_ne!(lab.plan("research", &["quoting"])["plan_id"], id);
        let error = refused(&mut lab.cmd("research", &submit), 2);
        assert!(error.contains("--approve-plan"), "{error}");
    }

    // The operator's ceiling binds a campaign that asks for more.
    fs::write(&file, settings.replace("300", "199")).unwrap();
    let error = refused(&mut lab.cmd("research", &["plan", "quoting"]), 1);
    assert!(error.contains("request 1–199 seconds"), "{error}");
    fs::write(&file, format!("# {PRIVATE}\n{settings}")).unwrap();
    let mut commented = lab.plan("research", &["quoting"]);
    let digest = commented["sources"]["environment_sha256"].take();
    assert_ne!(digest, reviewed["sources"]["environment_sha256"]);
    commented["sources"]["environment_sha256"] = reviewed["sources"]["environment_sha256"].clone();
    assert_eq!(commented, reviewed);

    for name in ["home/.tho/daemon.sock", "research/result", "launched"] {
        assert!(!lab.path(name).exists(), "{name}");
    }
}

#[test]
fn initialization_stays_inside_the_project() {
    let lab = Lab::new();
    assert!(!lab.path("home/.tho").exists());
    assert!(!lab.path("project/environment.toml").exists());
    let text = lab.ok("project", &["validate"]);
    assert!(text.contains("built-in defaults"), "{text}");
}
