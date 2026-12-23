use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;

use super::*;

fn read(directory: &Path) -> Frozen {
    let copy = Frozen::read(directory, None, &[]).unwrap();
    assert!(copy.inventory.check(&copy.excerpts));
    copy
}

#[test]
fn directory_handles_skip_links_credentials_private_trees_binary_and_special_files() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("project");
    fs::create_dir(&root).unwrap();
    let secret = base.join("outside.txt");
    fs::write(&secret, "outside").unwrap();
    symlink(&secret, root.join("link.md")).unwrap();
    symlink(&base, root.join("loop")).unwrap();
    fs::hard_link(&secret, root.join("alias.txt")).unwrap();
    let _socket = UnixListener::bind(root.join("socket.rs")).unwrap();

    for path in [
        "credentials.json",
        "id_rsa.txt",
        "account.key.json",
        "auth.local.json",
        ".env",
        ".hidden.md",
        "api_key.txt",
        "secrets.toml",
        "auth.json",
        "environment.toml",
        "data.pdf",
        "host\u{202e}.txt",
        "a\\b.rs",
        "bundle.min.js",
        "test.pb.go",
    ] {
        fs::write(root.join(path), "private").unwrap();
    }

    for name in ["target", "node_modules", ".git", "state", "login"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(root.join(name).join("draft.json"), "private").unwrap();
    }

    fs::write(root.join("not-text.py"), [1, 0, 255]).unwrap();
    fs::write(root.join("zero.rs"), b"x\0x").unwrap();
    fs::write(root.join("config.md"), "-----BEGIN PRIVATE KEY-----\n").unwrap();
    fs::write(root.join("useful.txt"), "visible").unwrap();
    let private = [&*root.join("state"), &*root.join("login")];
    let copy = Frozen::read(&root, None, &private).unwrap();
    assert!(copy.inventory.check(&copy.excerpts));
    assert_eq!(copy.excerpts.len(), 1);
    assert_eq!(copy.excerpts[0].text, "visible");
    assert!(copy.inventory.skipped > 15);
    assert!(Frozen::read(&root.join("state"), None, &private).is_err());
    assert!(Frozen::read(&root.join("../project"), None, &[]).is_err());
    assert!(Frozen::read(&root.join("loop/project"), None, &[]).is_err());
    assert!(Frozen::read(Path::new("relative"), None, &[]).is_err());

    for dir in [".git", ".ssh", ".aws", ".config/gcloud", "node_modules"] {
        let location = root.join(dir);
        fs::create_dir_all(&location).unwrap();
        fs::write(location.join("data.txt"), "private").unwrap();
        assert!(Frozen::read(&location, None, &[]).is_err());
    }
}

#[test]
fn stable_labels_complete_lines_and_frozen_content_survive_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(root.join("z.rs"), "last\r\nline").unwrap();
    fs::write(root.join("a.md"), "界\n".repeat(MAX_LINES + 2)).unwrap();
    fs::write(
        root.join("long.md"),
        format!("short\n{}", "a".repeat(MAX_EXCERPT)),
    )
    .unwrap();
    fs::write(root.join("too.txt"), "a".repeat(MAX_FILE + 1)).unwrap();
    let first = read(&root);
    let second = read(&root);
    assert_eq!(first.excerpts, second.excerpts);
    assert_eq!(first.inventory.shortened, 2);
    assert_eq!(first.excerpts.len(), 3);
    let entries = &first.excerpts;
    assert_eq!(entries[0].source.path, "a.md");
    assert_eq!(entries[0].source.last, MAX_LINES);
    assert_eq!(entries[1].text, "short\n");
    assert_eq!(entries[2].source.id, "s003");
    assert_eq!(entries[2].text, "last\r\nline");
    fs::write(root.join("z.rs"), "changed").unwrap();
    assert!(first.inventory.check(&first.excerpts));
    assert!(!first.inventory.check(&read(&root).excerpts));

    // A path that could leave the directory is never a readable label.
    // A filtered name is readable, and refused when a request is admitted.
    for (bad, readable) in [
        ("../x.md", false),
        ("/root.txt", false),
        ("inner//f.rs", false),
        ("dir/../x.py", false),
        ("auth.json", true),
        (".git/config.md", true),
    ] {
        let mut copy = first.inventory.clone();
        copy.entries[0].source.path = bad.into();
        assert_eq!(copy.consistent(), readable, "{bad}");
        assert!(!copy.check(&first.excerpts), "{bad}");
        assert!(!readable || !copy.admissible(), "{bad}");
    }
}

#[test]
fn reading_stops_at_the_input_budget_even_if_no_bytes_are_eligible() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();

    for i in 0..MAX_READ / MAX_FILE {
        fs::write(root.join(format!("{i:03}.txt")), vec![0; MAX_FILE]).unwrap();
    }

    fs::write(root.join("z.md"), "past the read budget").unwrap();
    let copy = read(&root);
    assert!(copy.inventory.limit_reached);
    assert!(copy.excerpts.is_empty());
}

#[test]
fn visits_depth_files_and_total_bytes_are_bounded() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let deep = root.join("level/".repeat(MAX_DEPTH + 1));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("too.md"), "out").unwrap();
    assert!(read(&root).excerpts.is_empty());

    for i in 0..MAX_FILES + 1 {
        fs::write(root.join(format!("{i:03}.txt")), "x").unwrap();
    }

    let copy = read(&root);
    assert_eq!(copy.excerpts.len(), MAX_FILES);
    assert!(copy.inventory.limit_reached);

    for i in 0..MAX_FILES + 1 {
        fs::write(root.join(format!("{i:03}.txt")), "a".repeat(MAX_EXCERPT)).unwrap();
    }

    let copy = read(&root);
    assert!(copy.inventory.limit_reached);
    assert_eq!(copy.bytes, MAX_TOTAL);

    for i in 0..MAX_VISITS + 1 {
        fs::write(root.join(format!(".{i}")), "").unwrap();
    }

    let copy = read(&root);
    assert!(copy.inventory.limit_reached);
    assert!(copy.inventory.skipped <= MAX_VISITS);
}
