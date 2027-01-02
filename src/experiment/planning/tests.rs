//! Admission and replay with injected paths. No ambient settings or tools.

mod compat;
mod desktop;
mod options;
mod progress;
mod recovery;
mod responses;

use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::{
    contract::{Role, Validation},
    journal::Journal,
    *,
};
use crate::experiment::{
    process::Status,
    service::HomeLock,
    session::drafts::Local,
    worker::{Observation, ReadOnlyReply},
};

const OPERATOR: &str = r#"
version = 1
worker = "codex"
max_elapsed_seconds = 12
[providers.codex]
executable = "offline"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.codex]
provider = "codex"
model = "offline"
"#;
const CHOICE: &str = r#"{"version":1,"ids":["s002"]}"#;
const QUESTION: &str = r#"{"version":1,"answer":{"kind":"clarification","question":"Which host?","why":"Profiling requires access."}}"#;

struct Lab {
    _root: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    draft: Draft,
}

impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("state");
        let project = root.path().canonicalize().unwrap().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(project.join("a.txt"), "never retain this").unwrap();
        fs::write(project.join("b.rs"), "first\nsecond\n").unwrap();
        let local = Local {
            directory: Some(&project),
            greeting: "intro",
        };
        let brief = Brief::new("Why?", None, false).unwrap();
        let draft = Drafts::new(home.clone())
            .create(&brief, &Origin::Typed, &local)
            .unwrap();
        fs::write(home.join("environment.toml"), OPERATOR).unwrap();
        fixture::program(&home);
        Self {
            _root: root,
            home,
            project,
            draft,
        }
    }

    fn request(&self) -> Submission {
        self.preview(true).grant().unwrap()
    }

    fn preview(&self, inspect: bool) -> Preview {
        let launch = serde_json::from_value(json!({
            "grant":"codex", "operator":{"codex":{
                "executable":self.home.join("offline"),"cli_version":"0.179.0","model":"offline","sandbox":"read-only"
            }}, "ceiling":12, "login":{"home": self.home, "config":null}
        })).unwrap();
        Preview::freeze(
            &self.draft,
            &self.home,
            inspect,
            Launches::fixture(launch, Need::Both),
            self.home.clone().into_os_string(),
        )
        .unwrap()
    }

    fn admit(&self, submission: &Submission) -> Result<Journal, Error> {
        Journal::admit(&self.home, submission, "test-owner", "test-build")
    }

    // Hold the owner's lock only for the call. Readers probe it afterwards.
    fn reconcile(&self) -> Option<Hold> {
        reconcile(&HomeLock::held(&self.home))
    }

    fn history(&self) -> Result<Option<History>, Error> {
        History::load(&self.home, &self.draft.id, None)
    }
}

fn reply(text: &str) -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(0),
        observation: Observation::default(),
        message: Ok(text.to_owned()),
    }
}

#[test]
fn the_canonical_v1_brief_is_independent_of_import_or_session_identity() {
    let lab = Lab::new();
    let typed = lab.request().inputs;
    assert_eq!(
        typed.brief,
        "version = 1\nkind = \"question\"\nquestion = \"Why?\"\nreview_required = false\n"
    );
    assert_eq!(
        typed.brief_sha256,
        "811055a2751c6e79ce4dbf215e4b10660031577ce815be0519d78326a0205cf2"
    );
    let imported = lab.project.join("idea.toml");
    fs::write(
        &imported,
        "kind='question'\nversion=1\nquestion='  Why? '\n",
    )
    .unwrap();
    let (brief, hash) = Brief::read(&imported).unwrap();
    assert_ne!(hash, typed.brief_sha256);
    assert_eq!(brief.definition().unwrap(), typed.brief);
    assert_eq!(Brief::frozen(&typed.brief).unwrap(), brief);
    assert_ne!(brief.reviewed(true).definition().unwrap(), typed.brief);
    assert_ne!(
        brief.adding("Context").unwrap().definition().unwrap(),
        typed.brief
    );
    assert!(Brief::frozen(&typed.brief.replace("version = 1", "version = 2")).is_err());
    assert!(Brief::frozen(&format!("{}\n", typed.brief)).is_err());
}

#[test]
fn authorization_covers_the_job_scope_operator_transport_and_budget() {
    let mut lab = Lab::new();
    // Recreate the ST.2g schema. Reading and denied requests never upgrade it.
    journal::open(&lab.home)
        .unwrap()
        .execute_batch(
            "DROP TABLE proposal_heads; DROP TABLE proposals;
        ALTER TABLE drafts DROP COLUMN directory_id; PRAGMA user_version=1;",
        )
        .unwrap();
    lab.draft = Drafts::new(lab.home.clone()).load(&lab.draft.id).unwrap();
    assert!(lab.draft.directory_id.is_none());
    let job = lab.request();
    let serialized = serde_json::to_vec(&job).unwrap();

    for modify in [
        |j: &mut Submission| j.inputs.seconds -= 1,
        |j: &mut Submission| j.inputs.calls = 1,
        |j: &mut Submission| j.inputs.revision += 1,
        |j: &mut Submission| j.inputs.id = format!("proposal-{}", "1".repeat(32)),
        |j: &mut Submission| j.inputs.environment_sha256 = "a".repeat(64),
        |j: &mut Submission| j.inputs.snapshot_sha256 = "a".repeat(64),
        |j: &mut Submission| j.grant.name = "codex".into(),
        |j: &mut Submission| j.grant.inputs_sha256.clear(),
        |j: &mut Submission| j.path.push(b'x'),
        |j: &mut Submission| j.excerpts[0].text.push('x'),
        |j: &mut Submission| j.excerpts[0].source.path = "../b.rs".into(),
        |j: &mut Submission| j.excerpts.swap(0, 1),
    ] {
        let mut changed: Submission = serde_json::from_slice(&serialized).unwrap();
        modify(&mut changed);
        assert!(lab.admit(&changed).is_err());
        assert!(lab.history().unwrap().is_none());
    }

    assert!(!journal::exists(&journal::open(&lab.home).unwrap()).unwrap());
    lab.admit(&job).unwrap();
    assert!(journal::exists(&journal::open(&lab.home).unwrap()).unwrap());
    assert!(lab.admit(&job).is_err());
    assert_eq!(lab.reconcile(), None);
    assert!(lab.admit(&job).is_err());
    assert_eq!(
        lab.history().unwrap().unwrap().record.stop,
        Some(record::Stop::Interrupted)
    );
}

#[test]
fn a_rehashed_assignment_still_has_to_match_the_operator_and_named_roles() {
    let lab = Lab::new();
    let text = format!("{OPERATOR}\n[agents.alias]\nprovider='codex'\nmodel='offline'\n");
    fs::write(lab.home.join("environment.toml"), text).unwrap();

    for modify in [
        |j: &mut Submission| j.inputs.profile = "alias".into(),
        |j: &mut Submission| j.inputs.reviewer.as_mut().unwrap().profile = "alias".into(),
        |j: &mut Submission| j.inputs.reviewer.as_mut().unwrap().launch_sha256 = "1".repeat(64),
        |j: &mut Submission| j.inputs.reviewer = None,
        |j: &mut Submission| j.inputs.profile.clear(),
        |j: &mut Submission| j.launch.reviewer = None,
    ] {
        let mut changed = lab.request();
        modify(&mut changed);
        changed.grant.inputs_sha256 = hash(&changed.inputs).unwrap();
        assert!(lab.admit(&changed).is_err());
        assert!(lab.history().unwrap().is_none());
    }

    lab.admit(&lab.request()).unwrap();
    let saved = lab.history().unwrap().unwrap().record;
    assert_eq!(saved.inputs.profile, "codex");
    assert_eq!(saved.inputs.reviewer.unwrap().profile, "codex");
}

#[test]
fn superseded_and_duplicate_results_cannot_replace_accepted_evidence() {
    let lab = Lab::new();
    let mut job = lab.request();
    let mut journal = lab.admit(&job).unwrap();
    let accepted = journal.record.accepted_ms;
    assert_eq!(journal.record.deadline_ms, accepted + 12000);
    assert!(journal.record.begin(Role::Propose, accepted).is_err());
    journal.record.begin(Role::Select, accepted).unwrap();
    journal.save().unwrap();
    let id = journal.record.attempts[0].id.clone();
    assert!(
        journal
            .record
            .complete("other", reply(CHOICE), 1, accepted + 1, &mut job.excerpts)
            .is_err()
    );
    journal
        .record
        .complete(&id, reply(CHOICE), 1, accepted + 1, &mut job.excerpts)
        .unwrap();
    assert!(job.excerpts.is_empty());
    journal.save().unwrap();
    assert!(
        journal
            .record
            .complete(&id, reply(CHOICE), 1, accepted + 1, &mut vec![])
            .is_err()
    );
    assert!(
        journal
            .record
            .begin(Role::Propose, accepted + 12000)
            .is_err()
    );
    journal.record.begin(Role::Propose, accepted + 2).unwrap();
    journal.save().unwrap();
    let second = journal.record.attempts[1].id.clone();
    assert!(
        journal
            .record
            .complete(&id, reply(QUESTION), 1, accepted + 1, &mut vec![])
            .is_err()
    );
    journal
        .record
        .complete(&second, reply(QUESTION), 2, accepted + 4, &mut vec![])
        .unwrap();
    journal.save().unwrap();
    let sealed = lab.history().unwrap().unwrap();
    assert!(!sealed.record.held());
    assert_eq!(sealed.record.selected[0].text, "first\nsecond\n");
    assert!(
        !serde_json::to_string(&sealed.record)
            .unwrap()
            .contains("never retain this")
    );
    assert!(journal.record.begin(Role::Propose, accepted + 3).is_err());
    assert!(journal.save().is_err());
    assert_eq!(lab.history().unwrap().unwrap().sha256, sealed.sha256);
}

#[test]
fn owner_loss_fences_the_old_writer_even_if_a_late_answer_is_valid() {
    let lab = Lab::new();
    let mut job = lab.request();
    let mut writer = lab.admit(&job).unwrap();
    writer
        .record
        .begin(Role::Select, writer.record.accepted_ms)
        .unwrap();
    writer.save().unwrap();
    let id = writer.record.attempts[0].id.clone();
    let hold = lab.reconcile().unwrap();
    assert_eq!(
        hold,
        Hold::Unsettled {
            draft: lab.draft.id.clone(),
            proposal: job.inputs.id.clone(),
        }
    );
    assert!(hold.to_string().contains(&lab.draft.id), "{hold}");
    writer
        .record
        .complete(
            &id,
            reply(CHOICE),
            1,
            writer.record.accepted_ms + 1,
            &mut job.excerpts,
        )
        .unwrap();
    assert!(writer.save().is_err());
    assert!(lab.admit(&lab.request()).is_err());
    let saved = lab.history().unwrap().unwrap();
    assert_eq!(saved.record.stop, Some(record::Stop::Uncertain));
    assert!(saved.record.outstanding());
    assert!(saved.record.selected.is_empty());
}

#[test]
fn replay_rejects_inconsistent_bytes_even_with_a_recomputed_outer_digest() {
    let lab = Lab::new();
    let mut job = lab.request();
    let mut journal = lab.admit(&job).unwrap();
    let mut record = journal.record.clone();
    record.begin(Role::Select, record.accepted_ms).unwrap();
    let id = record.attempts[0].id.clone();
    record
        .complete(
            &id,
            reply(CHOICE),
            1,
            record.accepted_ms + 1,
            &mut job.excerpts,
        )
        .unwrap();
    record.begin(Role::Propose, record.accepted_ms + 1).unwrap();
    journal.record = record.clone();
    journal.save().unwrap();
    assert!(lab.history().is_ok());
    let db = journal::open(&lab.home).unwrap();

    for modify in [
        |r: &mut record::Record| r.version = 3,
        |r: &mut record::Record| r.version = 1,
        |r: &mut record::Record| r.grant.name = ORIGINAL_GRANT.into(),
        |r: &mut record::Record| r.deadline_ms += 1,
        |r: &mut record::Record| r.inputs.brief.push(' '),
        |r: &mut record::Record| r.owner.clear(),
        |r: &mut record::Record| r.selected[0].text.push('!'),
        |r: &mut record::Record| r.attempts[0].id.push('!'),
        |r: &mut record::Record| r.attempts[0].request.version = 0,
        |r: &mut record::Record| r.attempts[0].schema_sha256.clear(),
        |r: &mut record::Record| r.attempts[1].stdin_sha256.clear(),
        |r: &mut record::Record| {
            r.attempts[0].completion.as_mut().unwrap().validation = Validation::Proposal
        },
        |r: &mut record::Record| {
            r.attempts[0].completion.as_mut().unwrap().message = Ok(QUESTION.into())
        },
        |r: &mut record::Record| {
            r.attempts[0]
                .completion
                .as_mut()
                .unwrap()
                .observation
                .observed_model = Some("another".into())
        },
    ] {
        let mut altered = record.clone();
        modify(&mut altered);
        let bytes = serde_json::to_vec(&altered).unwrap();
        db.execute(
            "UPDATE proposals SET body=?,sha256=?",
            (&bytes, digest(&bytes)),
        )
        .unwrap();
        assert!(lab.history().is_err());
    }
}
