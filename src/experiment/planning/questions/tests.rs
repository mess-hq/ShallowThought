//! Exercise the public API and actual owner in child processes, never
//! changing the test harness's cwd, home, PATH or provider settings.

mod bounds;
mod double;

use std::env;
use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::{Value, json};

use super::*;
use crate::experiment::planning::{Submission, contract::Role, desktop::Phase, journal, review};
use crate::experiment::private_dir;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/question-attachments");
const PATHS: [&str; 3] = [
    "notes/method.md",
    "data/baseline.csv",
    "checks/expected.json",
];

fn copy_project(dir: &Path) {
    for path in PATHS
        .into_iter()
        .chain(["question.toml", "notes/sibling.md"])
    {
        let destination = dir.join(path);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(Path::new(EXAMPLE).join(path), destination).unwrap();
    }
}

#[test]
fn offline_attachments() {
    for omit in [false, true] {
        let tmp = private_dir(&env::temp_dir()).unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let home = root.join("state");
        let project = root.join("project");
        copy_project(&project);
        double::install(&root, omit);

        let run = |mode: &str| {
            let status = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "experiment::planning::questions::tests::client",
                    "--nocapture",
                ])
                .current_dir(&root)
                .env_clear()
                .env("THO_TEST_ATTACHMENTS", mode)
                .env("THO_HOME", &home)
                .env("CODEX_HOME", root.join("login"))
                .env("HOME", &root)
                .env("PATH", &root)
                .status()
                .unwrap();
            assert!(status.success());
        };

        run(if omit { "omit" } else { "select" });
        assert!(root.join("proposal").is_file());
        fs::remove_dir_all(project).unwrap();
        fs::remove_file(root.join("offline")).unwrap();
        fs::remove_file(home.join("environment.toml")).unwrap();
        run("verify");
        assert!(!root.join("login/4.stdin").exists());
    }
}

#[test]
fn client() {
    let Ok(mode) = env::var("THO_TEST_ATTACHMENTS") else {
        return;
    };
    let home = service::home_path().unwrap();

    if mode == "verify" {
        reopen(&home);
        return;
    }

    let offer = Question::open(Path::new("project/question.toml"))
        .unwrap()
        .preview()
        .unwrap();
    let d = offer.disclosure();
    let id = d.id.to_owned();
    let expected = d.snapshot.unwrap().clone();
    let brief = d.brief.to_owned();
    assert_eq!(d.calls, 3);
    assert!(d.agents.contains("offline-planner") && d.agents.contains("offline-reviewer"));
    let labels = d.eligible().collect::<Vec<_>>();
    assert_eq!(labels.len(), 1);
    let x = &labels[0];
    let source = json!({"id":x.id, "path":x.path, "first":x.first, "last":x.last});
    assert_eq!(
        source,
        json!({"id":"s001","path":PATHS[0],"first":1,"last":3})
    );
    assert_eq!(Some(x.text), expected.text(PATHS[0]));
    assert_eq!(expected.manifest().len(), 3);
    parity(&expected);
    bounds::owner_commitment(&home);
    bounds::minimum_budget(&home);
    bounds::private_only(&home);
    bounds::retired_revision(&home);
    assert!(offer.preview.disclosure().is_err());
    assert!(!Path::new("login/1.stdin").exists());
    assert!(History::load(&home, d.draft, None).unwrap().is_none());

    let note = Path::new("project").join(PATHS[0]);
    fs::rename(&note, "project/previous").unwrap();
    fs::write(&note, "CHANGED41").unwrap();
    let changed = Question::open(Path::new("project/question.toml"))
        .unwrap()
        .preview()
        .unwrap();
    assert_ne!(
        expected.manifest_sha256(),
        changed.disclosure().snapshot.unwrap().manifest_sha256()
    );
    assert!(changed.submit(&id, &AtomicBool::new(false)).is_err());

    stale(&home);
    offer.submit(&id, &AtomicBool::new(false)).unwrap();
    let history = wait(&home, &id);
    service::admin(service::Request::Stop).unwrap();
    assert_eq!(verify(&id).unwrap().as_ref(), Some(&expected));
    assert_eq!(fs::read_to_string(note).unwrap(), "CHANGED41");
    check_requests(&history, &expected, &brief, source, mode == "omit");
    fs::write("proposal", id).unwrap();
}

fn parity(expected: &Snapshot) {
    let other = Path::new("elsewhere");
    copy_project(other);
    let declared = Question::open(&other.join("question.toml"))
        .unwrap()
        .preview()
        .unwrap();
    let mut files = expected
        .manifest()
        .iter()
        .map(|e| e.file.clone())
        .collect::<Vec<_>>();
    files.reverse();
    let typed = Question::new(
        other,
        "Can a shorter polling interval save CPU without slowing scans?",
        None,
        false,
        files,
    )
    .unwrap()
    .preview()
    .unwrap();
    assert_ne!(declared.disclosure().id, typed.disclosure().id);
    assert_eq!(declared.disclosure().brief, typed.disclosure().brief);
    assert_eq!(declared.disclosure().agents, typed.disclosure().agents);
    assert_eq!(typed.disclosure().snapshot, Some(expected));
    assert_eq!(declared.disclosure().snapshot, Some(expected));
    let pinned = Question::open(&other.join("question.toml")).unwrap();
    fs::rename(other, "moved").unwrap();
    copy_project(other);
    assert!(pinned.preview().is_err());
    fs::remove_dir_all(other).unwrap();
    fs::remove_dir_all("moved").unwrap();
}

fn stale(home: &Path) {
    let preview = Question::open(Path::new("project/question.toml"))
        .unwrap()
        .preview()
        .unwrap();
    let draft = preview.disclosure().draft.to_owned();
    let submission = preview.preview.grant().unwrap();
    let job = serde_json::to_value(&submission).unwrap();

    for (pointer, replacement) in [
        ("/inputs/attachments/contents/1", json!("different bytes")),
        (
            "/inputs/attachments/manifest/0/file/purpose",
            json!("experiment"),
        ),
        (
            "/inputs/attachments/manifest/0/file/description",
            json!("changed"),
        ),
        (
            "/inputs/attachments/manifest/0/recipients",
            json!("retained_only"),
        ),
        (
            "/inputs/attachments/manifest/0/file/path",
            json!("other.json"),
        ),
        ("/inputs/reviewer/profile", json!("writer")),
        ("/inputs/revision", json!(2)),
        ("/excerpts/0/text", json!("different note")),
        ("/inputs/attachments", Value::Null),
    ] {
        let mut changed = job.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        let submission: Submission = serde_json::from_value(changed).unwrap();
        let result = service::plan(Task::Propose(Box::new(submission)), &AtomicBool::new(false));
        assert!(
            matches!(result, Err(Error::Invalid(_))),
            "{pointer}: {result:?}"
        );
        assert!(History::load(home, &draft, None).unwrap().is_none());
    }

    bounds::changed_manifest(submission);
    assert!(!Path::new("login/1.stdin").exists());
}

fn wait(home: &Path, id: &str) -> History {
    let until = Instant::now() + Duration::from_secs(30);

    loop {
        let history = History::by_id(home, id).unwrap();

        // A settled selector can be between journal commits. The owner
        // still holds the proposal until the planner settles.
        if history.record.held() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }

        let view = history.reading().unwrap();

        if view.phase == Phase::Supported {
            return history;
        }

        assert!(
            Instant::now() < until
                && matches!(
                    view.phase,
                    Phase::Admitted | Phase::Planning | Phase::PlanSaved | Phase::Reviewing
                ),
            "{view:?} {:?}",
            history.record.attempts
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn check_requests(history: &History, snapshot: &Snapshot, brief: &str, source: Value, omit: bool) {
    let text = snapshot.text(PATHS[0]).unwrap();
    let excerpt = json!({"source":source, "text":text});
    let mut workspaces = std::collections::HashSet::new();

    for (index, (role, schema, model)) in [
        ("select", Role::Select.schema(), "offline-planner"),
        ("propose", Role::Propose.schema(), "offline-planner"),
        (
            "methodology",
            review::Role::Methodology.schema(),
            "offline-reviewer",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let read = |ext| fs::read_to_string(format!("login/{}.{ext}", index + 1)).unwrap();
        assert!(workspaces.insert(read("workspace")));
        assert_eq!(read("schema"), schema);
        let args = read("args");
        assert!(args.contains(&format!("--model\n{model}\n")));
        let raw = read("stdin");
        let request: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(request["brief"], brief);
        assert_eq!(request["role"], role);

        let recorded = if index < 2 {
            serde_json::to_string(&history.record.attempts[index].request).unwrap()
        } else {
            let db = journal::open(&service::home_path().unwrap()).unwrap();
            let bytes: Vec<u8> = db
                .query_row(
                    "SELECT body FROM review_events WHERE proposal=? AND number=1",
                    [&history.record.inputs.id],
                    |row| row.get(0),
                )
                .unwrap();
            let event: Value = serde_json::from_slice(&bytes).unwrap();
            event["entry"]["intent"]["reviewer_stdin"]
                .as_str()
                .unwrap()
                .into()
        };

        assert_eq!(raw, recorded);

        if index == 0 {
            assert_eq!(request["inventory"], json!([source]));
            assert!(request.get("excerpts").is_none() && !raw.contains("M11"));
        } else {
            assert!(request.get("inventory").is_none());

            if omit {
                assert!(!raw.contains("M11") && !raw.contains(PATHS[0]));
            } else {
                assert_eq!(request["excerpts"], json!([excerpt]));
            }
        }

        for hidden in [
            "[[attachments]]",
            "CHANGED41",
            "SIBLING37",
            "sibling.md",
            "CSV29",
            "CHECK31",
            "B17",
            "C23",
            PATHS[1],
            PATHS[2],
            &snapshot.manifest()[0].sha256,
            &snapshot.manifest()[1].sha256,
            env::current_dir().unwrap().to_str().unwrap(),
        ] {
            assert!(!raw.contains(hidden) && !args.contains(hidden) && !schema.contains(hidden));
        }
    }

    assert_eq!(history.record.selected.len(), usize::from(!omit));
    assert!(!Path::new("login/4.stdin").exists());
    println!(
        "Selector, planner, conditional reviewer: 1 call each. Selected: {}.",
        !omit
    );
}

fn reopen(home: &Path) {
    let id = fs::read_to_string("proposal").unwrap();
    let snapshot = verify(&id).unwrap().unwrap();

    for path in PATHS {
        assert_eq!(
            snapshot.text(path).unwrap().as_bytes(),
            fs::read(Path::new(EXAMPLE).join(path)).unwrap()
        );
    }

    let runs = Connection::open(home.join("runs.sqlite3")).unwrap();
    assert_eq!(
        runs.query_row("SELECT COUNT(*) FROM runs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let good = journal::open(home).unwrap();
    let (record, sha) = journal::find(&good, &id).unwrap();
    let body = serde_json::to_string(&record).unwrap();
    assert!(!body.contains("SIBLING37") && !body.contains("sibling.md"));
    assert!(!body.contains(env::current_dir().unwrap().to_str().unwrap()));
    drop(good);

    let missing = format!(
        "{},",
        serde_json::to_string(snapshot.text(PATHS[2]).unwrap()).unwrap()
    );

    for (old, new) in [("CHECK31", "ALTERED"), (&*missing, ""), ("C23", "C24")] {
        let copy = private_dir(home.parent().unwrap()).unwrap();
        fs::copy(
            home.join("drafts.sqlite3"),
            copy.path().join("drafts.sqlite3"),
        )
        .unwrap();
        let db = journal::open(copy.path()).unwrap();
        assert!(body.contains(old));
        let bad = body.replace(old, new).into_bytes();
        db.execute(
            "UPDATE proposals SET body=?, sha256=? WHERE id=?",
            (&bad, digest(&bad), &id),
        )
        .unwrap();
        let err = History::by_id(copy.path(), &id).err().unwrap().to_string();
        assert!(err.contains("damaged planning record"), "{err}");
    }

    assert_eq!(History::by_id(home, &id).unwrap().sha256, sha);
    println!("Reopened three complete files offline. No experiments. Damaged copies refused.");
}
