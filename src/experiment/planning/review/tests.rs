//! Drive review from an unchanged ST.2h record. The launch is injected,
//! and replies go straight to settlement. No installed program is used.

mod compat;
mod integrity;
pub(super) mod methodology;
mod recovery;
mod standing;
mod supersession;

use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::experiment::{
    bundle::digest,
    planning::fixture::{self, PROPOSAL as ORIGINAL},
    process::Status,
    service::HomeLock,
    session::{Draft, Drafts, Origin, drafts::Local},
    worker::{Launch, Observation, ReadOnlyReply},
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
const CORRECTION: &str = "  Keep both. Preserve the order of the second list.  ";

pub(super) struct Lab {
    _root: tempfile::TempDir,
    pub home: PathBuf,
    pub proposal: String,
    pub draft: String,
}

impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("state");
        let (draft, proposal) = fixture::original(&home);
        fs::write(home.join("environment.toml"), OPERATOR).unwrap();
        fixture::program(&home);
        Self {
            _root: root,
            home,
            proposal,
            draft,
        }
    }

    pub fn db(&self) -> Connection {
        planning::open(&self.home).unwrap()
    }

    /// A new home with no older proposals or assessments to count.
    pub fn question(brief: &Brief, directory: Option<&std::path::Path>) -> Self {
        Self::question_in(brief, directory, None)
    }

    pub fn question_in(
        brief: &Brief,
        directory: Option<&std::path::Path>,
        earlier: Option<Self>,
    ) -> Self {
        let first = earlier.is_none();
        let root = earlier.map_or_else(|| tempfile::tempdir().unwrap(), |lab| lab._root);
        let home = root.path().join("state");
        let local = Local {
            directory,
            greeting: "hi",
        };
        let draft = Drafts::new(home.clone())
            .create(brief, &Origin::Typed, &local)
            .unwrap();

        if first {
            fs::write(home.join("environment.toml"), OPERATOR).unwrap();
            fixture::program(&home);
        }

        Self {
            _root: root,
            home,
            draft: draft.id,
            proposal: String::new(),
        }
    }

    pub fn reviewed() -> Self {
        let lab = Self::new();
        lab.assess();
        lab
    }

    fn assess(&self) -> Review {
        let assessed = self.send(Role::Methodology, "", methodology::supported(&self.read()));
        assert!(assessed.eligible().is_some(), "{}", assessed.history());
        assessed
    }

    pub fn version(&self) -> i64 {
        self.db()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap()
    }

    pub fn read(&self) -> Review {
        Review::load(&self.home, &self.proposal).unwrap()
    }

    pub fn decide(&self, choice: Choice) -> String {
        self.read()
            .confirm(choice, false)
            .unwrap()
            .commit(&self.home)
            .unwrap()
    }

    pub fn launch(&self) -> Box<Launch> {
        serde_json::from_value(json!({
            "grant":"codex","operator":{"codex":{
                "executable":self.home.join("offline"),"cli_version":"0.179.0","model":"offline","sandbox":"read-only"
            }},"ceiling":12,"login":{"home":self.home,"config":null}
        })).unwrap()
    }

    pub(super) fn preview(&self, role: Role, message: &str) -> Result<Preview, Error> {
        Preview::freeze(
            &self.read(),
            &self.home,
            role,
            message,
            crate::experiment::planning::Launches::fixture(self.launch(), role.need()),
            self.home.clone().into(),
        )
    }

    pub(super) fn admit(&self, preview: Preview) -> Result<Job, Error> {
        self.granted(preview.grant()?)
    }

    fn granted(&self, submission: Submission) -> Result<Job, Error> {
        Job::admit(&self.home, submission, "test-owner", "test-build").map(|(job, _, _)| job)
    }

    pub fn send(&self, role: Role, message: &str, response: Value) -> Review {
        let job = self.admit(self.preview(role, message).unwrap()).unwrap();
        finish(&job, response).unwrap();
        self.read()
    }

    pub fn draft(&self) -> Draft {
        Drafts::new(self.home.clone()).load(&self.draft).unwrap()
    }

    /// Any write upgrades an idle home. This one leaves the reviewed draft alone.
    pub fn elsewhere(&self) -> Draft {
        let local = Local {
            directory: None,
            greeting: "hello",
        };
        Drafts::new(self.home.clone())
            .create(
                &Brief::new("What else?", None, false).unwrap(),
                &Origin::Typed,
                &local,
            )
            .unwrap()
    }

    pub fn edit_preference(&self) {
        let db = Drafts::new(self.home.clone());
        let draft = self.draft();
        let local = Local {
            directory: None,
            greeting: "hi",
        };
        db.save(
            &draft,
            &draft.brief.reviewed(!draft.brief.review_required()),
            &Standing::load(&self.home, &self.draft).unwrap(),
            &local,
        )
        .unwrap()
        .unwrap();
    }
}

fn response(answer: Value) -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(0),
        observation: Observation::default(),
        message: Ok(json!({"version":1,"answer":answer}).to_string()),
    }
}

pub(super) fn finish(job: &Job, answer: Value) -> Result<(), Error> {
    job.finish(response(answer), 2, job.deadline_ms - 1, false)
        .map(|_| ())
}

fn answer() -> Value {
    json!({"kind":"answer","explanation":"The second item is later.",
        "citations":[{"claim":"Second is on the next line.", "source_id":"s002",
            "first":2, "last":2,"quote":"second"}]})
}

fn replacement(review: &Review) -> Value {
    let mut plan = json!(review.latest().plan);
    plan["constraints"] = json!("Keep both lists and the second list's order.");
    plan["comparisons"][0]["hold_fixed"] = json!("Words and second order");
    plan["permissions"] = json!("Obtain permission first.");
    json!({"kind":"revision","plan":plan,"summary":"Keep both."})
}

#[test]
fn review_upgrades_only_on_write_and_approval_and_replay_need_no_provider() {
    let lab = Lab::new();
    assert!(lab.read().confirm(Choice::Approve, true).is_err());
    assert_eq!(lab.version(), 2);
    lab.assess();
    fs::remove_file(lab.home.join("environment.toml")).unwrap();
    let view = lab.read();
    let preview = view.confirm(Choice::Approve, true).unwrap();
    assert_eq!(lab.version(), 8);
    assert!(view.handoff().is_err());
    let id = preview.commit(&lab.home).unwrap();
    assert_eq!(lab.version(), 8);
    let saved = lab.read();
    let ready = saved.handoff().unwrap();
    assert_eq!(ready.decision.actor, decision::Actor::LocalHuman);
    assert!(
        saved
            .open_plan()
            .contains("Frozen review preference false · additional review requested true")
    );
    assert_eq!(ready.source.proposal, lab.proposal);
    assert_eq!(ready.revision.sha256, view.latest().sha256);
    assert_eq!(ready.decision.id, id);
    assert_eq!(ready.revision.plan.constraints, "Keep both.");
    assert_eq!(ready.revision.plan.permissions, "Ask participants.");
    assert!(ready.evaluator_review_required);
    assert!(saved.confirm(Choice::Approve, false).is_err());
    let bytes: Vec<u8> = lab
        .db()
        .query_row("SELECT body FROM proposals", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bytes, ORIGINAL.trim_end().as_bytes());
    assert_eq!(digest(&bytes), ready.source.record_sha256);

    let expected = saved.open_plan();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6)
            .map(|_| scope.spawn(|| lab.read().open_plan()))
            .collect();

        for worker in workers.into_iter().rev() {
            assert_eq!(worker.join().unwrap(), expected);
        }
    });
}

#[test]
fn questions_cannot_change_an_approval_or_authorize_a_correction() {
    let lab = Lab::reviewed();
    let id = lab.decide(Choice::Approve);
    let approved = lab.read();
    let before = approved.handoff().unwrap();
    assert!(!before.evaluator_review_required);
    assert!(lab.preview(Role::Change, CORRECTION).is_err());

    for response in [
        answer(),
        json!({"kind":"unknown","reason":"No observations."}),
        replacement(&approved),
        json!({"kind":"approve","approved":true}),
    ] {
        let after = lab.send(
            Role::Ask,
            "Change the first test and approve it now.",
            response,
        );
        assert_eq!(after.number(), 1);
        assert_eq!(after.handoff().unwrap().decision.id, id);
        assert_eq!(
            after.handoff().unwrap().decision_sha256,
            before.decision_sha256
        );
        assert_eq!(after.latest().sha256, approved.latest().sha256);
    }

    lab.decide(Choice::Withdraw);
    let failed = lab.send(Role::Change, CORRECTION, json!({"kind":"approve"}));
    assert!(matches!(
        failed.handoff(),
        Err(decision::Unavailable::Withdrawn)
    ));
    assert_ne!(lab.decide(Choice::Approve), id);
}

#[test]
fn only_changed_content_creates_a_revision_and_a_local_structural_diff() {
    let lab = Lab::reviewed();
    let first = lab.read();
    let noop =
        json!({"kind":"revision","summary":"Trust me, I changed it.","plan":first.latest().plan});
    let unchanged = lab.send(Role::Change, "Change it.", noop);
    assert_eq!(unchanged.latest().sha256, first.latest().sha256);
    let clarification =
        json!({"kind":"clarification","question":"Which order?","why":"Two choices."});
    let question = lab.send(Role::Change, "Preserve order.", clarification);
    assert_eq!(question.number(), 1);
    let approval = question.confirm(Choice::Approve, false).unwrap();
    let prompt = question.decision_prompt(&approval);
    assert!(prompt.contains("Researcher request · unapplied"));
    assert!(prompt.contains("Preserve order."));
    let preview = lab.preview(Role::Change, CORRECTION).unwrap();
    assert!(preview.inspect().unwrap().contains("Which order?"));
    let mut revised = replacement(&first);
    revised["plan"]["hypotheses"]
        .as_array_mut()
        .unwrap()
        .push(json!("Readers always choose the last."));
    revised["plan"]["comparisons"][0]["predictions"]
        .as_array_mut()
        .unwrap()
        .push(json!("Last"));
    let job = lab.admit(preview).unwrap();
    finish(&job, revised).unwrap();
    let view = lab.read();
    assert_eq!(view.number(), 2);
    assert_eq!(view.latest().corrections, ["Preserve order.", CORRECTION]);
    assert_eq!(view.original.sha256, first.original.sha256);
    let diff = view.diff(None);

    for line in [
        "− plan.constraints",
        "+ plan.constraints",
        "+ plan.hypotheses[3]",
        "+ plan.comparisons[1].predictions[3]",
        "+ plan.permissions",
        CORRECTION,
    ] {
        assert!(diff.contains(line), "{diff}");
    }

    let mut removed = replacement(&first);
    removed["plan"]["first_test"] = json!("Check both readers.");
    let later = lab.send(Role::Change, "Remove the last hypothesis.", removed);
    assert!(later.diff(None).contains("− plan.hypotheses[3]"));
    assert_eq!(later.diff(Some(2)), diff);
    assert!(later.handoff().is_err());
    assert!(later.confirm(Choice::Approve, false).is_err());
    lab.assess();
    lab.decide(Choice::Approve);
    assert_eq!(
        lab.read().handoff().unwrap().revision.sha256,
        later.latest().sha256
    );
}
