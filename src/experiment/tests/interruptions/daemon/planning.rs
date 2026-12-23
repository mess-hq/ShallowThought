//! Stop the real service path at deterministic boundaries. The pause points
//! only exist in the test executable. The client talks through a PTY.

use super::*;
use crate::experiment::{planning::History, session::Drafts};

const OPERATOR: &str = r#"
version = 1
worker = "codex"
[codex]
executable = "planner"
cli_version = "0.179.0"
model = "test-model"
sandbox = "read-only"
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
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    fcntl_setfl(&*master, fcntl_getfl(&*master).unwrap() | OFlags::NONBLOCK).unwrap();
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);

    while !bytes.ends_with("› ".as_bytes()) {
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
    let (master, slave) = generated::terminal_pair();
    let client = f
        .client("tho")
        .current_dir(f.root.path().join("project"))
        .env("THO_TEST_TERMINAL", "1")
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
    let until = Instant::now() + Duration::from_secs(20);

    while !history(&f).contains("invalid reply") {
        assert!(Instant::now() < until, "{}", history(&f));
        std::thread::sleep(Duration::from_millis(20));
    }

    next.stop(&f);
    f.calls(&["called", "called"]);
}
