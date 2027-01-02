use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::Path;

use super::super::{
    Attachment, Brief, Drafts, Local, MAX_SUBMISSION, Offer, Purpose, Question, QuestionFile, Root,
    Snapshot,
};
use super::{AtomicBool, History, PATHS, Submission, Task, service};
use crate::experiment::planning::record::Record;
use crate::experiment::planning::{hash, journal, questions::file, review::Standing};

fn capture(dir: &Path, files: Vec<Attachment>) -> Result<Snapshot, crate::experiment::Error> {
    let record: Record =
        serde_json::from_str(include_str!("../../tests/v2/profiles.json")).unwrap();
    let root = Root::open(dir, None, &[&dir.join("state")]).unwrap();
    let settings = record.inputs.settings();
    let snapshot = Snapshot::capture(&root, None, files, &settings)?;
    assert!(snapshot.admissible());
    let projected = snapshot.project();
    assert!(snapshot.consistent(&settings, &projected.inventory));
    assert!(projected.inventory.check(&projected.excerpts));
    Ok(snapshot)
}

fn note(path: &str) -> Attachment {
    Attachment {
        path: path.into(),
        purpose: Purpose::Planning,
        description: None,
    }
}

#[test]
fn versions_purposes_and_agent_settings_are_strict() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("question.toml");
    let first = "version=1\nkind='question'\nquestion='Why?'\n";
    let second = first.replace("version=1", "version=2");
    let declaration = "[[attachments]]\npath='review.md'\npurpose='planning'\n";
    let valid = format!("{second}{declaration}");
    fs::write(&path, &valid).unwrap();
    assert!(Brief::open(&path).is_err());
    let file = Question::open(&path).unwrap().file;
    assert_eq!(file.attachments, [note("review.md")]);
    let brief = file.brief.definition().unwrap();
    assert_eq!(
        QuestionFile::parse(first.as_bytes())
            .unwrap()
            .brief
            .definition()
            .unwrap(),
        brief
    );
    assert_eq!(
        QuestionFile::parse(second.as_bytes())
            .unwrap()
            .brief
            .definition()
            .unwrap(),
        brief
    );

    for invalid in [
        format!("{first}{declaration}"),
        format!("{first}attachments=[]"),
        format!("{first}planning_seconds=1"),
        format!("{second}planning_seconds=0"),
        format!("{second}planning_seconds=301"),
        format!("{second}planning_seconds=1.0"),
        format!("{second}planning_seconds=-1"),
        format!("{second}grant_planning=true"),
        format!("{second}executable='PRIVATE_UNKNOWN'"),
        valid.replace("version=2", "version=3"),
        valid.replace("planning", "PRIVATE_UNKNOWN"),
        valid.replace("purpose='planning'", ""),
        valid.replace("review.md", "question.toml"),
        format!("{valid}purpose='evaluation'"),
        format!("{valid}path='other.csv'"),
        format!("{valid}recipients=['writer']"),
        format!("{valid}extra='PRIVATE_UNKNOWN'"),
        format!("{valid}[roles]\nplanner='missing'"),
        format!("{valid}[agents.unused]\nprovider='codex'\nmodel='unused'"),
    ] {
        fs::write(&path, invalid).unwrap();
        let error = Question::open(&path).unwrap_err().to_string();
        assert!(!error.contains("PRIVATE_UNKNOWN") && !error.contains(path.to_str().unwrap()));
    }

    let choices =
        format!("{valid}[agents.a]\nprovider='codex'\nmodel='offline'\n[roles]\nplanner='a'");
    let parsed = QuestionFile::parse(choices.as_bytes()).unwrap();
    assert_eq!(parsed.selected.unwrap().roles.planner.as_deref(), Some("a"));
    assert_eq!(parsed.brief.definition().unwrap(), brief);
}

#[test]
fn exact_limits_or_no_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let mut files = Vec::new();

    for i in 0..9 {
        let path = format!("{i}.md");
        fs::write(dir.join(&path), "a").unwrap();
        files.push(note(&path));
    }

    assert!(capture(&dir, files.clone()).is_err());
    files.pop();
    assert_eq!(capture(&dir, files.clone()).unwrap().manifest().len(), 8);
    files.truncate(3);
    files[0].description = Some("é".repeat(128));
    let full = "\"".repeat(6144);
    fs::write(dir.join("0.md"), &full).unwrap();
    fs::write(dir.join("1.md"), &full).unwrap();
    fs::write(dir.join("2.md"), "a".repeat(4096)).unwrap();
    let snapshot = capture(&dir, files.clone()).unwrap();
    assert_eq!(snapshot.text("0.md"), Some(full.as_str()));
    fs::write(dir.join("2.md"), "a".repeat(4097)).unwrap();
    assert!(capture(&dir, files.clone()).is_err());
    files.truncate(1);
    files[0].description.as_mut().unwrap().push('x');
    assert!(capture(&dir, files.clone()).is_err());
    files[0].description = None;

    for bad in [
        vec![0xff],
        vec![0],
        vec![],
        vec![b'x'; 6145],
        vec![b'\n'; 161],
        b"-----BEGIN RSA PRIVATE KEY-----".to_vec(),
    ] {
        fs::write(dir.join("0.md"), bad).unwrap();
        assert!(capture(&dir, files.clone()).is_err());
    }

    let exact = "é\r\n".repeat(160);
    fs::write(dir.join("0.md"), &exact).unwrap();
    assert_eq!(
        capture(&dir, files).unwrap().text("0.md"),
        Some(exact.as_str())
    );
    let path = format!("{}.txt", "a".repeat(236));
    fs::write(dir.join(&path), "x").unwrap();
    assert!(capture(&dir, vec![note(&path)]).is_ok());
    let over = format!("x{path}");
    fs::write(dir.join(&over), "x").unwrap();
    assert!(capture(&dir, vec![note(&over)]).is_err());
}

#[test]
fn no_aliases_discovery_links_or_private_trees() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let dir = temp.path().canonicalize().unwrap();

    for sub in ["notes", "state", ".ssh"] {
        fs::create_dir(dir.join(sub)).unwrap();
        fs::write(dir.join(sub).join("a.txt"), "text").unwrap();
    }

    for name in [
        "a.txt",
        "A.txt",
        "credentials.json",
        "auth.json",
        "a\\b.md",
        ".hidden.md",
        "*.md",
    ] {
        fs::write(dir.join(name), "data").unwrap();
    }

    let _socket = UnixListener::bind(dir.join("socket.md")).unwrap();
    fs::create_dir(dir.join("dir.md")).unwrap();
    symlink("a.txt", dir.join("link.txt")).unwrap();
    symlink("notes", dir.join("folder")).unwrap();
    fs::hard_link(dir.join("notes/a.txt"), dir.join("alias.txt")).unwrap();
    assert!(Root::open(&dir.join("folder"), None, &[]).is_err());
    assert!(Root::open(&dir.join(".ssh"), None, &[]).is_err());

    for bad in [
        "",
        "../a.txt",
        "./a.txt",
        "notes/../a.txt",
        "state/a.txt",
        "notes//a.txt",
        "https://example.test/a.txt",
        "a\\b.md",
        "*.md",
        ".hidden.md",
        "credentials.json",
        "auth.json",
        "dir.md",
        "missing.md",
        "socket.md",
        "link.txt",
        "folder/a.txt",
        "alias.txt",
        "notes/a.txt",
        "A.txt",
        "a.txt",
        dir.join("a.txt").to_str().unwrap(),
    ] {
        let error = capture(&dir, vec![note("a.txt"), note(bad)])
            .unwrap_err()
            .to_string();
        assert!(!error.contains(dir.to_str().unwrap()), "{bad}");
    }
}

pub(super) fn owner_commitment(home: &Path) {
    let path = Path::new("project/question.toml");
    let disclosure: serde_json::Value =
        serde_json::from_str(&file::plan(path, true).unwrap()).unwrap();
    let id = disclosure["request_id"].as_str().unwrap();
    let db = journal::open(home).unwrap();
    let admit = |job: &Submission| journal::Journal::admit(home, job, "offline", "fixture");
    let reopen = || file::reopen(home, path, id).unwrap();

    let mut changed = reopen();
    changed.inputs.seconds -= 1;
    changed.grant.inputs_sha256 = hash(&changed.inputs).unwrap();
    assert!(changed.grant.check(&changed.inputs));
    assert!(admit(&changed).is_err());
    let mut missing = reopen();
    missing.reviewed_sha256 = None;
    assert!(admit(&missing).is_err());

    // Failure after validation rolls the preview consumption back together
    // with the grant. No daemon or second journal participates.
    db.execute_batch(
        "CREATE TRIGGER fail_admission BEFORE INSERT ON proposals
         BEGIN SELECT RAISE(ABORT, 'fixture rollback'); END;",
    )
    .unwrap();
    let failed = admit(&reopen()).err().unwrap();
    assert!(failed.to_string().contains("fixture rollback"), "{failed}");
    db.execute_batch("DROP TRIGGER fail_admission").unwrap();
    let pending = file::pending(&db, id).unwrap().unwrap();
    assert_eq!(disclosure["terms_sha256"], pending.sha256);
    assert!(History::load(home, &pending.draft, None).unwrap().is_none());
    assert!(!Path::new("login/1.stdin").exists());
}

pub(super) fn minimum_budget(home: &Path) {
    let path = Path::new("project/minimum.toml");
    fs::write(
        path,
        "version = 2\nkind = 'question'\nquestion = 'Why?'\nplanning_seconds = 1\n",
    )
    .unwrap();
    let disclosure: serde_json::Value =
        serde_json::from_str(&file::plan(path, true).unwrap()).unwrap();
    let id = disclosure["request_id"].as_str().unwrap();
    let job = file::reopen(home, path, id).unwrap();
    let owner = service::HomeLock::held(home);
    journal::Journal::admit(home, &job, "offline", "fixture").unwrap();

    // Measure the durable deadline without depending on process startup.
    let db = journal::open(home).unwrap();
    let (record, _) = journal::find(&db, id).unwrap();
    assert_eq!(record.inputs.seconds, 1);
    assert_eq!(record.deadline_ms - record.accepted_ms, 1000);
    assert!(file::pending(&db, id).unwrap().is_none());
    assert!(record.attempts.is_empty());
    assert!(journal::reconcile(&owner).is_none());
    assert!(!Path::new("login/1.stdin").exists());
}

pub(super) fn private_only(home: &Path) {
    let files = vec![
        Attachment {
            purpose: Purpose::Experiment,
            ..note(PATHS[1])
        },
        Attachment {
            purpose: Purpose::Evaluation,
            ..note(PATHS[2])
        },
    ];
    let offer = Question::new(Path::new("project"), "Why?", None, false, files)
        .unwrap()
        .preview()
        .unwrap();
    let shown = offer.disclosure();
    assert_eq!(shown.calls, 2);
    assert_eq!(shown.eligible().count(), 0);
    assert_eq!(shown.snapshot.unwrap().manifest().len(), 2);
    assert!(offer.preview.disclosure().is_err());
    let draft = shown.draft.to_owned();
    let mut preview = offer.preview;
    preview.path = vec![b'x'; MAX_SUBMISSION / 3];
    assert!(Offer::new(preview).is_err());
    assert!(History::load(home, &draft, None).unwrap().is_none());
}

pub(super) fn retired_revision(home: &Path) {
    let offer = Question::open(Path::new("project/question.toml"))
        .unwrap()
        .preview()
        .unwrap();
    let id = offer.disclosure().id.to_owned();
    let drafts = Drafts::new(home.into());
    let draft = drafts.load(offer.disclosure().draft).unwrap();
    let local = Local {
        directory: None,
        greeting: "question",
    };
    drafts
        .save(
            &draft,
            &draft.brief.reviewed(true),
            &Standing::Absent,
            &local,
        )
        .unwrap()
        .unwrap();
    let error = offer
        .submit(&id, &AtomicBool::new(false))
        .unwrap_err()
        .to_string();
    assert!(error.contains("draft changed"), "{error}");
    assert!(History::load(home, &draft.id, None).unwrap().is_none());
}

pub(super) fn changed_manifest(mut submission: Submission) {
    // A self-consistent new manifest still cannot spend the original grant.
    let mut changed = serde_json::to_value(&submission.inputs.attachments).unwrap();
    changed["manifest"][0]["file"]["description"] = "another description".into();
    let snapshot: Snapshot = serde_json::from_value(changed.clone()).unwrap();
    changed["manifest_sha256"] = hash(&snapshot.manifest()).unwrap().into();
    submission.inputs.attachments = Some(serde_json::from_value(changed).unwrap());
    assert!(submission.inputs.consistent());
    let error = service::plan(Task::Propose(Box::new(submission)), &AtomicBool::new(false))
        .unwrap_err()
        .to_string();
    assert!(error.contains("fresh preview"), "{error}");
}
