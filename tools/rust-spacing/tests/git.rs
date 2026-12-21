//! The changed-code gate end to end, against disposable Git history.
//!
//! These tests run the installed `git`, so they are opt-in like the other
//! Git qualifications in this repository:
//! `cargo test --manifest-path tools/rust-spacing/Cargo.toml -- --ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BASE: &str = "fn old(x: bool) {\n    let y = x;\n    if y {\n        drop(y);\n    }\n\n    drop(x);\n}\nfn next() {}\n";

struct Repo {
    dir: PathBuf,
}

impl Repo {
    fn new(name: &str) -> Repo {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("git-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let repo = Repo { dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    fn with_base(name: &str) -> Repo {
        let repo = Repo::new(name);
        repo.write("src/lib.rs", BASE);
        repo.commit("base");
        repo.git(&["checkout", "-q", "-b", "change"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = isolated("git", &self.dir).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.dir.join(path), text).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn spacing(&self, args: &[&str]) -> (i32, String, String) {
        run(&self.dir, args)
    }
}

/// A command isolated from the developer's Git configuration.
fn isolated(program: &str, dir: &Path) -> Command {
    let mut command = Command::new(program);

    command
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid");

    command
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = isolated(env!("CARGO_BIN_EXE_rust-spacing"), dir)
        .args(args)
        .output()
        .unwrap();

    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (status.code().unwrap(), text(stdout), text(stderr))
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn inherited_gaps_pass_and_unstaged_edge_edits_fail() {
    let repo = Repo::with_base("inherited");
    assert_eq!(repo.spacing(&["check", "--base", "main"]).0, 0);

    // An unstaged edit inside the `if` body stays away from both edges.
    repo.write("src/lib.rs", &BASE.replace("drop(y);", "drop((y, 1));"));
    let (status, out, _) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!((status, out.as_str()), (0, ""));

    // An unstaged edit on the line above the `if` owns that gap.
    repo.write("src/lib.rs", &BASE.replace("let y = x;", "let y = !x;"));
    let (status, out, err) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!(status, 1, "{err}");
    assert!(out.starts_with("src/lib.rs:3: S002 "), "{out}");
    assert_eq!(out.lines().count(), 1);
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn a_committed_deleted_separator_fails() {
    let repo = Repo::with_base("deleted");
    repo.write("src/lib.rs", &BASE.replacen("    }\n\n", "    }\n", 1));
    repo.commit("join");

    let (status, out, _) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!(status, 1);
    assert!(out.starts_with("src/lib.rs:6: S002 "), "{out}");
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn new_tracked_files_are_checked_in_full() {
    let repo = Repo::with_base("new-file");
    repo.write("src/new.rs", "fn a() {}\nfn b() {}\n");

    // Untracked files are outside the comparison until Git knows them.
    assert_eq!(repo.spacing(&["check", "--base", "main"]).0, 0);

    repo.git(&["add", "-N", "src/new.rs"]);
    let (status, out, _) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!((status, out.lines().count()), (1, 1));
    assert!(out.starts_with("src/new.rs:2: S001 "), "{out}");
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn a_pure_rename_keeps_inherited_gaps() {
    let repo = Repo::with_base("rename");
    repo.git(&["mv", "src/lib.rs", "src/renamed.rs"]);
    repo.commit("rename");

    let (status, out, _) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!((status, out.as_str()), (0, ""));

    let (status, out, _) = repo.spacing(&["check", "--all"]);
    assert_eq!(status, 0);
    assert!(out.contains("src/renamed.rs:3: S002 "), "{out}");
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn a_missing_base_or_repository_fails_visibly() {
    let repo = Repo::with_base("missing");

    let (status, out, err) = repo.spacing(&["check", "--base", "no-such-branch"]);
    assert_eq!((status, out.as_str()), (2, ""));
    assert!(err.contains("`no-such-branch` is not a commit"), "{err}");

    // Stop discovery above this directory, which may sit inside a work tree.
    let outside = Path::new(env!("CARGO_TARGET_TMPDIR")).join("git-outside");
    fs::create_dir_all(&outside).unwrap();

    let output = isolated(env!("CARGO_BIN_EXE_rust-spacing"), &outside)
        .env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR"))
        .args(["check", "--all"])
        .output()
        .unwrap();

    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{err}");
    assert!(
        err.starts_with("rust-spacing: error: `git rev-parse --show-toplevel` failed"),
        "{err}"
    );
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn an_advisory_finding_alone_passes() {
    let repo = Repo::new("advisory");
    repo.write("src/lib.rs", "struct Report;\n\nimpl Report {}\n");
    repo.commit("base");
    repo.write(
        "src/lib.rs",
        "struct Report;\n\nfn render() {}\n\nimpl Report {}\n",
    );

    let (status, out, err) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!(status, 0, "{err}");
    assert!(out.starts_with("src/lib.rs:5: A001 advisory: "), "{out}");
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn a_reviewed_patch_applies_and_clears_only_the_change() {
    let repo = Repo::with_base("fix");
    let addition = "fn added(x: bool) {\n    let y = x;\n    if y {}\n    drop(y);\n}\n";
    repo.write("src/lib.rs", &format!("{BASE}{addition}"));
    assert_eq!(repo.spacing(&["check", "--base", "main"]).0, 1);

    let (status, patch, _) = repo.spacing(&["fix", "--base", "main"]);
    assert_eq!(status, 0);
    assert_eq!(
        patch.lines().filter(|line| *line == "+").count(),
        3,
        "{patch}"
    );
    repo.write("spacing.patch", &patch);
    repo.git(&["apply", "--check", "spacing.patch"]);
    repo.git(&["apply", "spacing.patch"]);
    fs::remove_file(repo.dir.join("spacing.patch")).unwrap();

    let (status, out, _) = repo.spacing(&["check", "--base", "main"]);
    assert_eq!((status, out.as_str()), (0, ""));
    assert_eq!(repo.spacing(&["fix", "--base", "main"]).1, "");

    // The inherited gaps remain for a later cleanup.
    let (_, all, _) = repo.spacing(&["check", "--all"]);
    assert!(
        all.contains("src/lib.rs:3: S002") && all.contains("src/lib.rs:9: S001"),
        "{all}"
    );
}

#[test]
#[ignore = "explicit local Git qualification of the changed-boundary gate"]
fn a_shallow_merge_checkout_compares_with_its_first_parent() {
    let repo = Repo::with_base("merge");
    repo.write("src/new.rs", "fn a() {}\nfn b() {}\n");
    repo.commit("change");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("src/other.rs", "fn c() {}\nfn d() {}\n");
    repo.commit("unrelated base work");
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", "change"]);

    // Like actions/checkout of refs/pull/N/merge with fetch-depth 2.
    let url = format!("file://{}", repo.dir.display());

    for (depth, expected) in [("2", 1), ("1", 2)] {
        let clone = repo.dir.with_file_name(format!("git-merge-depth-{depth}"));
        let _ = fs::remove_dir_all(&clone);
        let target = clone.to_str().unwrap();
        repo.git(&["clone", "-q", "--depth", depth, &url, target]);

        let (status, out, err) = run(&clone, &["check", "--base", "HEAD^1"]);
        assert_eq!(status, expected, "{out}{err}");

        if expected == 1 {
            assert_eq!(out.lines().collect::<Vec<_>>().len(), 1, "{out}");
            assert!(out.starts_with("src/new.rs:2: S001 "), "{out}");
        }
    }
}
