//! Stop the real service path at deterministic boundaries. The pause points
//! only exist in the test executable. The client talks through a PTY.

mod evaluator;
mod methodology;
mod perspectives;

use super::*;
use crate::experiment::{
    planning::{
        History, fixture,
        review::{Choice, Review},
    },
    session::Drafts,
};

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

fn setup() -> Fixture {
    let f = Fixture::new();
    f.configure(OPERATOR);
    let root = f.root.path();
    fs::create_dir(root.join("project")).unwrap();
    fs::write(root.join("project/question.md"), "Useful fact.\n").unwrap();
    let script = root.join("planner");
    fs::write(&script, r#"#!/bin/sh
set -eu
printf 'called\n' >> "$PATH/calls"
printf '%s\n' '{"type":"thread.started","thread_id":"offline"}' '{"type":"turn.started"}'
printf '%s\n' '{"type":"item.completed","item":{"id":"one","type":"agent_message","text":"{\"version\":1,\"ids\":[\"s001\"]}"}}'
printf '%s\n' '{"type":"turn.completed","usage":{"input_tokens":11,"output_tokens":7}}'
"#).unwrap();
    fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
    f
}

fn prompt(master: &mut File) -> String {
    read_to(master, "› ")
}

fn read_to(master: &mut File, end: &str) -> String {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    fcntl_setfl(&*master, fcntl_getfl(&*master).unwrap() | OFlags::NONBLOCK).unwrap();
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);

    while !bytes.ends_with(end.as_bytes()) {
        let mut buf = [0; 4096];

        match master.read(&mut buf) {
            Ok(0) => panic!("terminal closed"),
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("terminal read: {e}"),
        }

        assert!(
            Instant::now() < deadline,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
    }

    String::from_utf8(bytes).unwrap()
}

fn session(f: &Fixture) -> (File, std::process::Child) {
    session_pausing(f, "")
}

fn session_pausing(f: &Fixture, point: &str) -> (File, std::process::Child) {
    let (master, slave) = generated::terminal_pair();
    let client = f
        .client("tho")
        .current_dir(f.root.path().join("project"))
        .env("THO_TEST_TERMINAL", "1")
        .env("THO_TEST_POINT", point)
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .spawn()
        .unwrap();
    (master, client)
}

// Each consent names its own fresh code on the last line shown.
fn code(shown: &str) -> &str {
    let code = shown
        .split("Type ")
        .last()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    assert!(code.bytes().all(|c| c.is_ascii_digit()), "{shown}");
    code
}

fn submit(f: &Fixture, message: &str) {
    let (mut master, mut client) = session(f);

    for line in ["What is known?", "g", "d"] {
        prompt(&mut master);
        writeln!(master, "{line}").unwrap();
    }

    let preview = prompt(&mut master);
    writeln!(master, "{}", code(&preview)).unwrap();
    let receipt = prompt(&mut master);
    assert!(receipt.contains(message), "{receipt}");
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());
}

// Reopen a draft and stop at the consent for its next brief-only request.
fn reopen(f: &Fixture, draft: &str) -> (File, std::process::Child, String) {
    let (mut master, client) = session(f);

    for line in [draft, "g", "b"] {
        prompt(&mut master);
        writeln!(master, "{line}").unwrap();
    }

    let preview = prompt(&mut master);
    (master, client, preview)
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

// Reopen the draft and answer the accounting prompt. Enter declines.
fn account(f: &Fixture, draft: &str, accept: bool, message: &str) {
    let (mut master, mut client) = session(f);
    prompt(&mut master);
    writeln!(master, "{draft}").unwrap();
    let view = prompt(&mut master);
    assert!(view.contains("[A] Record that you accounted"), "{view}");
    writeln!(master, "a").unwrap();
    let ask = prompt(&mut master);
    assert!(ask.contains("Nothing is retried"), "{ask}");
    let answer = if accept { code(&ask) } else { "" };
    writeln!(master, "{answer}").unwrap();
    let receipt = prompt(&mut master);
    assert!(receipt.contains(message), "{receipt}");
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());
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
fn lost_acknowledgement_and_owner_loss_after_selection_never_launch_a_second_call() {
    let f = setup();
    let mut owner = f.configured("planning-selected", &[("THO_TEST_LOSE_REPLY", "1")]);
    submit(&f, "receipt unconfirmed");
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
    submit(&f, "Planning started");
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
    submit(&f, "Planning started");
    owner.checkpoint("planning-intent");
    owner.crash();
    assert!(history(&f).contains("Do not retry"));
    let mut next = f.serve("");
    assert!(history(&f).contains("Do not retry"));
    let draft = latest(&f);
    let refusal = format!("planning call for {draft} holds the execution slot");
    submit(&f, &refusal);
    finish(&mut f.client(SUBMIT), &refusal);
    account(&f, &draft, false, "Nothing recorded");
    finish(&mut f.client(SUBMIT), &refusal);
    f.calls(&[]);

    // Only the typed code records it. The lost call stays without a result
    // and nothing launches until a separate request is granted.
    account(&f, &draft, true, "unsettled call accounted for");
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
    submit(&f, "Planning started");
    settle(&f);

    next.stop(&f);
    f.calls(&["called", "called"]);
}

#[test]
fn losing_the_owner_before_the_admission_commit_keeps_the_previous_approval() {
    let f = setup();
    let home = f.root.path().join(".tho");
    let (draft, proposal) = fixture::reviewed(&home);
    decide(&home, &proposal, Choice::Approve);
    let decision = approval(&home, &proposal).unwrap();
    let mut owner = f.serve("planning-admission");
    let (mut master, mut client, preview) = reopen(&f, &draft);
    assert!(preview.contains(&format!("retires approval {decision}")));
    writeln!(master, "{}", code(&preview)).unwrap();
    owner.checkpoint("planning-admission");
    // Both writes are in the file by now. Only the rollback journal can
    // tell the next reader that neither was committed.
    let journal = home.join("drafts.sqlite3-journal");
    assert!(journal.metadata().unwrap().len() > 0);
    owner.crash();
    let refused = prompt(&mut master);
    assert!(refused.contains("Plan v1 · approved"), "{refused}");
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());

    assert_eq!(approval(&home, &proposal), Some(decision));
    assert!(History::load(&home, &draft, Some(2)).unwrap().is_none());
    f.calls(&[]);

    // The number was never taken, so a deliberate retry uses it.
    let mut next = f.serve("");
    let (mut master, mut client, preview) = reopen(&f, &draft);
    assert!(preview.contains("request 2"), "{preview}");
    writeln!(master, "{}", code(&preview)).unwrap();
    let receipt = prompt(&mut master);
    assert!(receipt.contains("Planning started"), "{receipt}");
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());
    assert_eq!(approval(&home, &proposal), None);
    settle(&f);
    next.stop(&f);
    f.calls(&["called"]);
}

#[test]
fn an_edit_that_needed_no_code_cannot_retire_an_approval_recorded_meanwhile() {
    let f = setup();
    let home = f.root.path().join(".tho");
    let (draft, proposal) = fixture::reviewed(&home);
    let saved = || Drafts::new(home.clone()).load(&draft).unwrap();
    let before = saved();
    let (mut master, mut client) = session_pausing(&f, "edit-verified");
    prompt(&mut master);
    writeln!(master, "{draft}").unwrap();
    prompt(&mut master);
    writeln!(master, "r").unwrap();

    // The session has verified that nothing is approved and is about to
    // save. Another terminal gets its approval in first.
    let waiting = read_to(&mut master, "ready edit-verified\r\n");
    assert!(!waiting.contains("Type "), "{waiting}");
    decide(&home, &proposal, Choice::Approve);
    let decision = approval(&home, &proposal).unwrap();
    writeln!(master).unwrap();
    let refused = prompt(&mut master).replace("\r\n", "\n");
    assert!(
        refused.contains(
            "The approval changed in another terminal.\n\
            Nothing was saved or started. Press L to reload and try again."
        ),
        "{refused}"
    );
    assert!(refused.contains("[L]"), "{refused}");
    assert_eq!(saved(), before);
    assert_eq!(approval(&home, &proposal), Some(decision.clone()));

    // After a reload the same key names that approval and needs its code.
    writeln!(master, "l").unwrap();
    prompt(&mut master);
    writeln!(master, "r").unwrap();
    let guard = prompt(&mut master);
    assert!(guard.contains(&format!("retires approval {decision}")));
    writeln!(master, "{}", code(&guard)).unwrap();
    read_to(&mut master, "ready edit-verified\r\n");
    writeln!(master).unwrap();
    assert!(prompt(&mut master).contains("Draft saved locally"));
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());
    assert_eq!(saved().revision, before.revision + 1);
    assert_eq!(approval(&home, &proposal), None);
    f.calls(&[]);
}
