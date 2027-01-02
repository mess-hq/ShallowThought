//! Stop the real service path at deterministic boundaries. The pause points
//! only exist in the test executable. A separate client holds typed previews.

mod client;
mod evaluator;
pub(super) mod methodology;
mod perspectives;

use super::*;
use crate::experiment::{
    planning::{
        History, fixture,
        review::{Choice, Review},
    },
    session::Drafts,
};
use client::Client;
use serde_json::json;

const OPERATOR: &str = r#"
version = 1
worker = "codex"
[providers.codex]
executable = "planner"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.codex]
provider = "codex"
model = "test-model"
"#;

const CLAUDE: &str = r#"
version = 1
worker = "claude"
[providers.claude]
executable = "planner"
cli_version = "2.1.353"
[agents.claude]
provider = "claude"
model = "claude-sonnet-4-6"
"#;

// Answers the login check, and records any call that carries a prompt.
const LOGIN: &str = r#"#!/bin/sh
set -eu
case "$*" in
    *"auth status --json")
        printf 'checked\n' >> "$PATH/calls"
        printf '%s' '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro"}'
        ;;
    *) printf 'called\n' >> "$PATH/calls"; exit 3 ;;
esac
"#;

pub(super) fn setup() -> Fixture {
    let f = Fixture::new();
    f.configure(OPERATOR);
    let root = f.root.path();
    fs::create_dir(root.join("project")).unwrap();
    fs::write(root.join("project/question.md"), "Useful fact.\n").unwrap();
    double(
        &root.join("planner"),
        r#"#!/bin/sh
set -eu
printf 'called\n' >> "$PATH/calls"
printf '%s\n' '{"type":"thread.started","thread_id":"offline"}' '{"type":"turn.started"}'
printf '%s\n' '{"type":"item.completed","item":{"id":"one","type":"agent_message","text":"{\"version\":1,\"ids\":[\"s001\"]}"}}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":11,"output_tokens":7}}'
"#,
    );
    f
}

fn submit(f: &Fixture, refusal: Option<&str>) {
    let mut client = Client::open(f);
    client.call(json!({"op":"create", "question":"What is known?", "review":false}));
    client.call(json!({"op":"propose", "inventory":true}));
    client.submit();

    if let Some(reason) = refusal {
        let error = client.refused();
        assert!(error.contains(reason), "{error}");
    } else {
        client.accepted("proposal-");
    }
}

fn reopen(f: &Fixture, draft: &str) -> (Client, String) {
    let mut client = Client::open(f);
    client.load(draft);
    let preview = client.call(json!({"op":"propose", "inventory":false}));
    (client, preview)
}

fn decide(home: &Path, proposal: &str, choice: Choice) {
    Review::load(home, proposal)
        .unwrap()
        .confirm(choice, false)
        .unwrap()
        .commit(home)
        .unwrap();
}

fn approval(home: &Path, proposal: &str) -> Option<String> {
    let review = Review::load(home, proposal).unwrap();
    review.handoff().ok().map(|a| a.decision.id.clone())
}

// Read the actual outstanding ID twice. Declining must leave the same
// request in place. Accounting must clear it without starting more work.
fn account(f: &Fixture, draft: &str, accept: bool) {
    let mut client = Client::open(f);
    client.load(draft);
    let query = json!({"op":"outstanding", "lost":true});
    let id = client.call(query.clone());
    assert!(!id.is_empty());

    if accept {
        assert_eq!(client.call(json!({"op":"account", "request":id})), id);
        assert!(client.call(query).is_empty());
    } else {
        client.call(json!({"op":"discard"}));
        assert_eq!(client.call(query), id);
    }
}

fn latest(f: &Fixture) -> String {
    let home = f.root.path().join(".tho");
    Drafts::new(home).recent(1).unwrap().remove(0).id
}

fn history(f: &Fixture) -> String {
    let home = f.root.path().join(".tho");
    let draft = Drafts::new(home.clone()).recent(1).unwrap().remove(0);
    History::load(&home, &draft.id, None)
        .unwrap()
        .unwrap()
        .details(&draft)
}

// The planner's fixed reply selects sources, so it never becomes a plan.
fn settle(f: &Fixture) {
    let until = Instant::now() + Duration::from_secs(20);

    while !history(f).contains("invalid reply") {
        assert!(Instant::now() < until, "{}", history(f));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn saving_a_review_preference_beside_a_live_run_preserves_the_attempt() {
    let f = super::fixture();
    fs::create_dir(f.root.path().join("project")).unwrap();
    let mut owner = f.serve("intent");
    let receipt = f.json(&format!("{SUBMIT} --json"));
    let run = receipt["run_id"].as_str().unwrap();
    let status = || f.json(&format!("tho status {run} --json"));

    // Hold the candidate intent open while the other client edits the draft.
    for _ in &ALL[..2] {
        owner.checkpoint("intent");
        owner.release();
    }

    owner.checkpoint("intent");
    let before = status();
    assert_eq!(before["outstanding"]["step"], "candidate");
    assert!(before["attempt_id"].is_string());
    f.calls(&ALL[..2]);

    let mut client = Client::open(&f);
    client.call(json!({"op":"create", "question":"Why is this slow?", "review":false}));
    let draft = latest(&f);
    client.call(json!({"op":"edit", "change":"toggle_review"}));
    client.submit();
    client.accepted(&draft);
    drop(client);

    let read = f.client(&format!("tho history {draft}")).output().unwrap();
    assert!(read.status.success(), "{read:?}");
    let text = String::from_utf8(read.stdout).unwrap();
    assert!(
        text.contains("Why is this slow?") && text.contains("revision 2"),
        "{text}"
    );
    assert!(text.contains("Evaluator review requested"), "{text}");
    assert!(text.contains("No planning request recorded"), "{text}");

    let after = status();

    for key in ["run_id", "attempt_id", "outstanding", "deadline_unix_ms"] {
        assert_eq!(after[key], before[key], "{key}");
    }

    assert_eq!(f.json("tho list --json").as_array().unwrap().len(), 1);
    f.calls(&ALL[..2]);
    owner.release();

    for _ in &ALL[3..] {
        owner.checkpoint("intent");
        owner.release();
    }

    let end = f.wait_state(run, "finished");
    assert_eq!(end["publication"], "published");
    assert_eq!(end["cleanup"], "confirmed");
    f.calls(&ALL);
    owner.stop(&f);
}

#[test]
fn lost_acknowledgement_and_owner_loss_after_selection_never_launch_a_second_call() {
    let f = setup();
    let mut owner = f.configured("planning-selected", &[("THO_TEST_LOSE_REPLY", "1")]);
    submit(&f, Some("receipt unconfirmed"));
    owner.checkpoint("planning-selected");
    f.calls(&["called"]);
    owner.crash();
    let root = f.root.path();
    fs::remove_file(root.join("planner")).unwrap();
    fs::remove_file(root.join(".tho/environment.toml")).unwrap();
    fs::remove_dir_all(root.join("project")).unwrap();

    for text in [
        "interrupted before dispatch",
        "Useful fact.",
        "11 input",
        "Selected [s001]",
    ] {
        let view = history(&f);
        assert!(view.contains(text), "{view}");
    }

    let mut next = f.serve("");
    assert!(history(&f).contains("interrupted before dispatch"));
    next.stop(&f);
    f.calls(&["called"]);
}

#[test]
fn an_unreadable_pending_planning_attempt_blocks_dispatch_but_not_inspection() {
    let f = setup();
    let mut owner = f.serve("planning-intent");
    submit(&f, None);
    owner.checkpoint("planning-intent");
    owner.crash();
    let path = f.root.path().join(".tho/drafts.sqlite3");
    let db = rusqlite::Connection::open(path).unwrap();
    assert_eq!(
        db.execute("UPDATE proposals SET body=x'00' WHERE held=1", [])
            .unwrap(),
        1
    );
    drop(db);
    let mut next = f.serve("");
    finish(&mut f.client("tho list"), "");
    // The row still names its draft, and the reason is no longer hidden.
    let refusal = format!("cannot check planning history for {}", latest(&f));
    finish(&mut f.client(SUBMIT), &refusal);
    finish(&mut f.client(SUBMIT), "damaged planning record");
    next.stop(&f);
    f.calls(&[]);
}

#[test]
fn an_unsettled_planning_intent_holds_the_slot_after_restart() {
    let f = setup();
    let mut owner = f.serve("planning-intent");
    submit(&f, None);
    owner.checkpoint("planning-intent");
    owner.crash();
    assert!(history(&f).contains("Do not retry"));
    let mut next = f.serve("");
    assert!(history(&f).contains("Do not retry"));
    let draft = latest(&f);
    let refusal = format!("planning call for {draft} holds the execution slot");
    submit(&f, Some(&refusal));
    finish(&mut f.client(SUBMIT), &refusal);
    account(&f, &draft, false);
    finish(&mut f.client(SUBMIT), &refusal);
    f.calls(&[]);

    // Only explicit accounting releases it. The lost call stays without a result
    // and nothing launches until a separate request is granted.
    account(&f, &draft, true);
    let home = f.root.path().join(".tho");
    let saved = Drafts::new(home.clone()).load(&draft).unwrap();
    let view = History::load(&home, &draft, None)
        .unwrap()
        .unwrap()
        .details(&saved);
    assert!(view.contains("Settlement, usage and observed model unknown"));
    // The slot no longer refuses a run. This one fails on its own input.
    let run = f.client(SUBMIT).output().unwrap();
    let reason = String::from_utf8(run.stderr).unwrap();
    assert!(
        !run.status.success() && !reason.contains("execution slot"),
        "{reason}"
    );
    assert!(reason.contains("no executable go on PATH"), "{reason}");
    f.calls(&[]);
    submit(&f, None);
    settle(&f);

    next.stop(&f);
    f.calls(&["called", "called"]);
}

#[test]
fn a_lost_accounting_reply_is_reconciled_by_history_without_resending() {
    let f = setup();
    let mut owner = f.serve("planning-intent");
    submit(&f, None);
    owner.checkpoint("planning-intent");
    let draft = latest(&f);
    let home = f.root.path().join(".tho");
    let live = History::load(&home, &draft, None).unwrap().unwrap();
    let id = live.cancellable().unwrap();
    let command = format!("tho account {id} --acknowledge-uncertainty");
    // The matching executable gets past handoff, but the owner still
    // refuses the exact ID while its planning job is active.
    finish(&mut f.client(&command), "no verified unsettled");
    owner.crash();
    let held = History::load(&home, &draft, None).unwrap().unwrap();
    let request = held.unsettled().unwrap();
    assert_eq!(request, id);
    let mut next = f.configured("", &[("THO_TEST_LOSE_REPLY", "1")]);
    let output = f.client(&command).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(
        message.contains("accounting receipt unconfirmed"),
        "{message}"
    );
    assert!(message.contains(request) && message.contains("tho history"));
    assert!(message.contains("Do not repeat"));
    next.stop(&f);

    let path = home.join("drafts.sqlite3");
    let saved = fs::read(&path).unwrap();
    let reopened = f
        .client(&format!("tho history {draft} request"))
        .output()
        .unwrap();
    assert!(reopened.status.success(), "{reopened:?}");
    let view = String::from_utf8(reopened.stdout).unwrap();
    assert!(view.contains(request) && view.contains("unsettled call accounted for"));
    assert!(view.contains("Settlement, usage and observed model unknown"));
    assert_eq!(fs::read(path).unwrap(), saved);
    assert!(owner_absent(&home).unwrap());
    f.calls(&[]);
}

#[test]
fn losing_the_owner_before_the_admission_commit_keeps_the_previous_approval() {
    let f = setup();
    let home = f.root.path().join(".tho");
    let (draft, proposal) = fixture::reviewed(&home);
    decide(&home, &proposal, Choice::Approve);
    let decision = approval(&home, &proposal).unwrap();
    let mut owner = f.serve("planning-admission");
    let (mut client, preview) = reopen(&f, &draft);
    assert!(preview.contains(&format!("retires approval {decision}")));
    client.submit();
    owner.checkpoint("planning-admission");
    // Both writes are in the file by now. Only the rollback journal can
    // tell the next reader that neither was committed.
    let journal = home.join("drafts.sqlite3-journal");
    assert!(journal.metadata().unwrap().len() > 0);
    owner.crash();
    let refused = client.refused();
    assert!(refused.contains("receipt unconfirmed"), "{refused}");
    let restored = client.load(&draft);
    assert!(restored.contains("Plan v1 · approved"), "{restored}");
    drop(client);

    assert_eq!(approval(&home, &proposal), Some(decision));
    assert!(History::load(&home, &draft, Some(2)).unwrap().is_none());
    f.calls(&[]);

    // The number was never taken, so a deliberate retry uses it.
    let mut next = f.serve("");
    let (mut client, preview) = reopen(&f, &draft);
    assert!(preview.contains("request 2"), "{preview}");
    client.submit();
    client.accepted("proposal-");
    drop(client);
    assert_eq!(approval(&home, &proposal), None);
    settle(&f);
    next.stop(&f);
    f.calls(&["called"]);
}

#[test]
fn an_edit_that_named_no_decision_cannot_retire_an_approval_recorded_meanwhile() {
    let f = setup();
    let home = f.root.path().join(".tho");
    let (draft, proposal) = fixture::reviewed(&home);
    let saved = || Drafts::new(home.clone()).load(&draft).unwrap();
    let before = saved();
    let mut client = Client::open(&f);
    client.load(&draft);
    let edit = json!({"op":"edit", "change":"toggle_review"});
    assert!(client.call(edit.clone()).is_empty());

    // The client observed no approval. Another writer now saves one.
    decide(&home, &proposal, Choice::Approve);
    let decision = approval(&home, &proposal).unwrap();
    client.submit();
    let refused = client.refused();
    assert!(
        refused.contains("Another client changed the approval"),
        "{refused}"
    );
    assert_eq!(saved(), before);
    assert_eq!(approval(&home, &proposal), Some(decision.clone()));

    client.load(&draft);
    let guard = client.call(edit);
    assert!(guard.contains(&format!("approval {decision}")));
    client.submit();
    client.accepted(&draft);
    assert_eq!(saved().revision, before.revision + 1);
    assert_eq!(approval(&home, &proposal), None);
    f.calls(&[]);
}
