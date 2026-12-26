//! Count launches and complete stdin receipts outside the journal. Recovery
//! sees only the intent, even when this observer knows nothing started.

use super::*;

const GRANT: &str = "--allow-provider echo";
const PROMPT: &str = include_str!("../../../../../../../examples/prov-5/prompt.txt");
const ONCE: &[&str] = &["start", "stdin"];

fn submit() -> String {
    SUBMIT
        .replace("codex.toml", "echo.toml")
        .replace("--allow-codex", GRANT)
}

fn direct(fault: &str) -> Fixture {
    let f = project();
    let root = f.root.path();
    let proposal = json!({"claim":"Preserves first occurrences.","source":ORDERED});
    // Shell builtins only. The fixture PATH has no HTTP client or interpreter.
    // No prompt or transcript in the independent log.
    double(
        &root.join("fixture-echo"),
        format!(
            r#"#!/bin/sh
set -eu
echo start >> "$PATH/observed"
prompt=
while IFS= read -r line; do
    prompt="$prompt$line
"
done
[ "$prompt$line" = '{PROMPT}original' ] || exit 94
echo stdin >> "$PATH/observed"
echo "diagnostic-marker header-marker auth-marker" >&2
IFS= read -r mode < "$PATH/mode" || :
case "$mode" in
    hold)
        : > "$PATH/received"
        while [ -d "$PATH" ] && [ ! -f "$PATH/release" ]; do :; done
        ;;
    malformed) echo "transcript-marker"; exit 0 ;;
    failure) echo '{proposal}'; exit 9 ;;
esac
# A lost owner can no longer collect a valid late answer.
trap '' PIPE
printf '%s\n' '{proposal}' || :
: > "$PATH/replied"
"#
        ),
    );
    fs::write(
        root.join("echo.toml"),
        "version=1\nworker='echo'\n[providers.echo]\nexecutable='fixture-echo'\ncli_version='1.0.0'\n[agents.echo]\nprovider='echo'\nmodel='fixture'\n",
    )
    .unwrap();
    mode(&f, fault);
    fs::write(root.join("observed"), "").unwrap();
    f
}

fn private_free(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);

    for marker in [
        "fixture-echo",
        "auth-marker",
        "header-marker",
        "diagnostic-marker",
        "transcript-marker",
    ] {
        assert!(!text.contains(marker), "private marker in evidence");
    }
}

fn check(f: &Fixture, view: &Value, expected: &[&str]) {
    let log = fs::read_to_string(f.root.path().join("observed")).unwrap();
    assert_eq!(log.lines().collect::<Vec<_>>(), expected);
    private_free(&serde_json::to_vec(view).unwrap());
    let db = Connection::open(f.database()).unwrap();
    let journal: Vec<u8> = db
        .query_row("SELECT journal FROM run WHERE id=1", [], |r| r.get(0))
        .unwrap();
    private_free(&journal);
}

fn refused(f: &Fixture, args: &str, reason: &str) {
    let output = f.client(args).output().unwrap();
    assert!(!output.status.success());
    private_free(&output.stdout);
    private_free(&output.stderr);
    assert!(String::from_utf8_lossy(&output.stderr).contains(reason));
}

#[test]
fn wrong_grants_and_a_cancelled_unstarted_assignment_disclose_nothing() {
    let f = direct("normal");
    let mut owner = f.serve("dispatch");
    refused(&f, &submit().replace(GRANT, "--allow-codex"), "matching");
    refused(&f, &submit().replace(GRANT, ""), GRANT);
    assert!(read_log(&f, "observed").is_empty());
    let client = f.client(&submit()).stdout(Stdio::piped()).spawn().unwrap();
    owner.checkpoint("dispatch");
    owner.crash();
    let receipt = status_json(client.wait_with_output().unwrap());
    let id = receipt["run_id"].as_str().unwrap();
    let mut next = f.serve("");
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    let stopped = f.wait_state(id, "cancelled");
    assert_eq!(stopped["worker"]["attempts"], json!([]));
    assert_eq!(f.json(&submit()), receipt);
    check(&f, &stopped, &[]);
    f.calls(&[]);
    next.stop(&f);
}

#[test]
fn losing_the_owner_on_either_side_of_stdin_keeps_one_unsettled_intent() {
    for delivered in [false, true] {
        let f = direct("hold");
        let mut owner = f.serve(if delivered { "" } else { "worker-intent" });
        let receipt = f.json(&submit());
        let id = receipt["run_id"].as_str().unwrap();

        if delivered {
            wait_for(&f, "received");
        } else {
            owner.checkpoint("worker-intent");
        }

        owner.crash();
        let offline = f.wait_state(id, "blocked");
        let attempt = offline["outstanding"]["id"].as_str().unwrap();
        assert_eq!(offline["worker"]["attempts"].as_array().unwrap().len(), 1);
        assert_eq!(offline["worker"]["attempts"][0]["id"], attempt);
        assert_eq!(offline["cleanup"], "unconfirmed");
        assert!(offline["worker"]["candidate_sha256"].is_null());
        let expected = if delivered { ONCE } else { &[] };
        check(&f, &offline, expected);
        let mut next = f.serve("");
        assert_eq!(f.json(&submit()), receipt);
        let resume = format!("tho resume {GRANT} --environment echo.toml {id}");
        refused(&f, &resume, "cleanup unconfirmed");

        if delivered {
            fs::write(f.root.path().join("release"), "").unwrap();
            wait_for(&f, "replied");
            let scratch = fs::read_dir(f.database().parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.join("assignment.json").exists())
                .unwrap();
            assert_eq!(fs::read(scratch.join("baseline.go")).unwrap(), b"original");
        }

        refused(
            &f,
            &format!("tho retry --trust-local {id} {attempt}"),
            "cleanup unconfirmed",
        );
        refused(
            &f,
            &submit().replace("--out result", "--out other"),
            "slot held",
        );
        let end = f.wait_state(id, "blocked");

        for key in ["outstanding", "worker", "cleanup", "deadline_unix_ms"] {
            assert_eq!(end[key], offline[key]);
        }

        check(&f, &end, expected);
        f.calls(&[]);
        next.stop(&f);
    }
}

#[test]
fn a_refused_launch_or_failed_turn_spends_the_only_attempt() {
    for fault in ["missing", "malformed", "failure", "hold", "late"] {
        let f = direct(fault);
        let mut owner = f.serve("worker-intent,worker-handoff");
        let receipt = f.json(&submit());
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("worker-intent");

        if fault == "missing" {
            fs::remove_file(f.root.path().join("fixture-echo")).unwrap();
        }

        owner.release();

        if fault == "hold" {
            wait_for(&f, "received");
            finish(&mut f.client(&format!("tho cancel {id}")), "");
        }

        owner.checkpoint("worker-handoff");

        if fault == "late" {
            finish(&mut f.client(&format!("tho cancel {id}")), "");
        }

        owner.release();
        let cancelled = matches!(fault, "hold" | "late");

        let state = if cancelled {
            "cancelled"
        } else {
            "worker_failed"
        };

        let end = f.wait_state(id, state);
        assert_eq!(end["cleanup"], "confirmed");
        assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
        assert!(end["worker"]["candidate_sha256"].is_null());
        assert_eq!(f.json(&submit()), receipt);
        let resume = format!("tho resume {GRANT} --environment echo.toml {id}");
        refused(&f, &resume, "UNRESOLVED");
        check(&f, &end, if fault == "missing" { &[] } else { ONCE });
        f.calls(&[]);
        owner.stop(&f);
    }
}

#[test]
fn a_third_protocol_inherits_generation_consent_review_recovery_and_replay() {
    let f = direct("hold");
    let mut owner = f.configured("worker-accepted", &[("OPENAI_API_KEY", "auth-marker")]);
    let receipt = f.json(&submit());
    let id = receipt["run_id"].as_str().unwrap();
    wait_for(&f, "received");
    let pending = f.json(&format!("tho status {id} --json"));
    let attempt = pending["outstanding"]["id"].as_str().unwrap();
    let mut client = f
        .client(&format!("tho attach {id}"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    observe(client.stdout.as_mut().unwrap(), attempt);
    kill(client);
    assert_eq!(f.json(&submit()), receipt);
    check(&f, &pending, ONCE);
    fs::write(f.root.path().join("release"), "").unwrap();
    owner.checkpoint("worker-accepted");
    owner.crash();
    fs::remove_file(f.root.path().join("fixture-echo")).unwrap();
    fs::remove_file(f.root.path().join("echo.toml")).unwrap();
    finish(&mut f.client(&format!("tho attach {id}")), "");
    let status = f.json(&format!("tho status {id} --json"));
    let sha = bundle::digest(ORDERED.as_bytes());
    assert_eq!(status["state"], "paused");
    assert_eq!(status["worker"]["candidate_sha256"], sha);
    assert_eq!(status["worker"]["runtime"], "echo");
    assert!(status["approved_candidate_sha256"].is_null());
    refused(
        &f,
        &format!("tho resume --trust-local {id}"),
        "--candidate-sha256",
    );
    refused(&f, &trust(id, &"0".repeat(64)), "matching");
    f.calls(&[]);
    finish(&mut f.client(&trust(id, &sha)), "");
    let end = finished(&f, &receipt);
    assert_eq!(end["approved_candidate_sha256"], sha);
    assert_eq!(end["worker"]["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(end["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(f.record()["version"], 5);
    finish(&mut f.client("tho daemon stop"), "");
    redeliver(&f, 0);
    check(&f, &end, ONCE);
    assert_eq!(read_log(&f, "publications"), ["published"]);
    let copy = Fixture::new();
    copy_files(&f.out, &copy.out);
    drop(f);
    check_copy(&copy);
}

fn check_copy(copy: &Fixture) {
    for entry in fs::read_dir(&copy.out).unwrap() {
        private_free(&fs::read(entry.unwrap().path()).unwrap());
    }

    verification::check_views(&copy.out);
    finish(&mut copy.client("tho replay --trust-local result"), "");
    copy.calls(&ALL[..3]);
    let record = copy.record();

    for (path, value, reason) in [
        (
            "/worker/attempts/0/id",
            json!("0".repeat(32)),
            "worker evidence",
        ),
        (
            "/worker/approved_candidate_sha256",
            json!("0".repeat(64)),
            "invalid evidence record",
        ),
        (
            "/worker/attempts/0/usage",
            json!({"input_tokens":1,"cached_input_tokens":2}),
            "worker evidence",
        ),
    ] {
        let mut changed = record.clone();
        *changed.pointer_mut(path).unwrap() = value;
        copy.replace_record(&changed);
        verification::refused(&copy.out, reason);
    }

    let mut changed = record.clone();
    changed["worker"]["attempts"][0]["completion"]["delivery"] = json!("model_started");
    copy.replace_record(&changed);
    verification::refused(&copy.out, "delivery");
    fs::write(copy.out.join("candidate"), SORTED).unwrap();
    let mut changed = record;
    changed["input_sha256"]["candidate"] = json!(bundle::digest(SORTED.as_bytes()));
    changed["worker"]["approved_candidate_sha256"] = changed["input_sha256"]["candidate"].clone();
    copy.replace_record(&changed);
    verification::refused(&copy.out, "worker evidence");
    copy.calls(&ALL[..3]);
}
