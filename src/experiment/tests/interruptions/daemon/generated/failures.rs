//! Drive admission, controls, stale deliveries and damaged evidence through the same owner.

use super::*;

#[test]
fn invalid_pins_and_non_regular_or_oversized_blobs_stop_before_admission() {
    let f = project();
    let root = f.root.path();
    let git = root.join("git");
    let script = fs::read_to_string(&git).unwrap();

    for (from, to) in [
        ("printf 'commit", "printf 'tag"),
        ("printf 'commit", "exit 1; printf 'commit"),
        ("100644 blob", "120000 blob"),
        ("100644 blob", "040000 tree"),
        ("\\treference", "\\tother"),
        ("printf 'original'", "printf '%65537s' x"),
    ] {
        let invalid = script.replace(from, to);
        assert_ne!(invalid, script);
        fs::write(&git, invalid).unwrap();
        finish(&mut f.client(SUBMIT), "full local commit");
        assert!(!root.join(".tho").exists() && !f.database().exists());
    }

    assert!(read_log(&f, "workers").is_empty());
    f.calls(&[]);
}

#[test]
fn a_worker_claim_cannot_bypass_a_failing_baseline() {
    let f = project();
    let launcher = f.root.path().join("source/evaluate.sh");
    let script = fs::read_to_string(&launcher).unwrap();
    fs::write(
        launcher,
        script.replace(
            "case \"$1\" in",
            "if [ \"$step\" = baseline ]; then exit 42; fi\ncase \"$1\" in",
        ),
    )
    .unwrap();
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let end = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    assert_eq!(end["worker"]["attempts"][0]["disposition"], "accepted");
    assert!(end["worker"]["claim"].is_string());
    assert_eq!(end["result"], "unresolved");
    assert_eq!(end["publication"], "published");
    assert!(
        end["latest"]
            .as_str()
            .unwrap()
            .contains("baseline failed (exit 42)")
    );
    assert_eq!(read_log(&f, "workers").len(), 1);
    f.calls(&ALL[..2]);
    owner.stop(&f);
}

#[test]
fn invalid_workers_never_reach_evaluation_and_clean_failure_releases_the_slot() {
    let f = project();
    let mut owner = f.serve("");

    for (n, (fault, diagnostic)) in [
        ("silent", "terminal event"),
        ("nonzero", "exit 7"),
        ("wrong-attempt", "another assignment or attempt"),
        ("wrong-assignment", "another assignment or attempt"),
        ("duplicate-event", "terminal event"),
        ("worker-verdict", "terminal event"),
        ("invalid-retry", "terminal event"),
        ("long-event", "terminal event"),
        ("empty", "invalid candidate"),
        ("package-only", "invalid candidate"),
        ("wrong-package", "invalid candidate"),
        ("invalid-utf8", "invalid candidate"),
        ("mismatch", "invalid candidate"),
        ("missing", "missing or linked"),
        ("symlink", "linked"),
        ("hardlink", "linked"),
        ("oversized", "oversized"),
        ("extra", "forbidden"),
        ("baseline", "forbidden"),
        ("assignment", "forbidden"),
        ("false-claim", "empty worker claim"),
        ("flood", "output limit"),
        ("flood-stderr", "output limit"),
        ("quota", "quota exhausted"),
        ("unauthenticated", "authentication missing"),
        ("refused", "worker refused"),
    ]
    .into_iter()
    .enumerate()
    {
        mode(&f, fault);
        let receipt = f.json(&SUBMIT.replace("--out result", &format!("--out trial{n}")));
        let id = receipt["run_id"].as_str().unwrap();
        let end = f.wait_state(id, "worker_failed");
        assert_eq!(end["result"], "unresolved");
        assert_eq!(end["publication"], "unpublished");
        assert_eq!(end["cleanup"], "confirmed");
        let action = end["next_action"].as_str().unwrap();

        match fault {
            "quota" => assert!(action.contains("budget")),
            "unauthenticated" => assert!(action.contains("operator configuration")),
            "refused" => assert!(action.contains("review the assignment")),
            _ => assert!(!action.contains("tho retry")),
        }

        assert!(
            end["latest"].as_str().unwrap().contains(diagnostic),
            "{fault}: {end}"
        );
        let worker = &end["worker"];
        assert!(worker["candidate_sha256"].is_null());
        let a = &worker["attempts"][0];
        assert!(a["usage"].is_null());
        assert!(a["elapsed_ms"].is_number());
        assert!(a["diagnostic"].as_str().unwrap().len() <= 512);
        let dest = f.root.path().join(format!("trial{n}"));
        assert!(!dest.exists());
        let saved = Store::open(&dest, true).unwrap();
        assert_eq!(saved.journal.input_sha256.len(), 4);
        assert_eq!(saved.journal.worker_attempts.len(), 1);
        let raw = saved.journal.worker_attempts[0]
            .completion
            .as_ref()
            .unwrap();
        assert!(
            raw.stdout.bytes().len() <= process::LIMIT
                && raw.stderr.bytes().len() <= process::LIMIT
        );
        drop(saved);
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "UNRESOLVED",
        );
        finish(
            &mut f.client(&format!(
                "tho retry --trust-local {id} {}",
                a["id"].as_str().unwrap()
            )),
            "unauthorized",
        );
        assert_eq!(read_log(&f, "workers").len(), n + 1);
        f.calls(&[]);
        println!("{fault} -> {}, no candidate, no evaluation", end["latest"]);
    }

    assert!(read_log(&f, "publications").is_empty());
    mode(&f, "");
    finished(&f, &f.json(SUBMIT));
    owner.stop(&f);
}

#[test]
fn explicit_retry_charges_both_attempts_and_supersedes_the_first() {
    let f = project();
    mode(&f, "retryable");
    let mut first = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    let failure = f.wait_state(id, "retryable");
    let previous = failure["attempt_id"].as_str().unwrap();
    assert_eq!(read_log(&f, "workers").len(), 1);
    assert!(failure["worker"]["candidate_sha256"].is_null());
    first.stop(&f);
    let mut service = f.serve("");
    finish(&mut f.client(&format!("tho attach {id}")), "");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "explicit worker retry",
    );
    finish(
        &mut f.client(&format!("tho retry {id} {previous}")),
        "--trust-local",
    );
    finish(
        &mut f.client(&format!("tho retry --trust-local {id} other")),
        "unauthorized",
    );
    assert_eq!(f.json(SUBMIT), receipt);
    f.calls(&[]);
    assert_eq!(read_log(&f, "workers").len(), 1);
    mode(&f, "hold");
    let retry = failure["next_action"].as_str().unwrap();
    finish(&mut f.client(retry), "");
    wait_for(&f, "writer.ready");
    finish(&mut f.client(retry), "settled failed attempt");
    let current = f.json(&format!("tho status {id} --json"));
    let second = current["attempt_id"].as_str().unwrap();
    assert_ne!(second, previous);
    assert_eq!(current["plan_id"], receipt["plan_id"]);
    assert_eq!(current["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(
        current["worker"]["attempts"][0],
        failure["worker"]["attempts"][0]
    );
    assert!(current["worker"]["candidate_sha256"].is_null());
    fs::write(f.root.path().join("release"), "").unwrap();
    let end = finished(&f, &receipt);
    let attempts = &end["worker"]["attempts"];
    assert_eq!(attempts[0]["disposition"], "retryable");
    assert_eq!(attempts[1]["disposition"], "accepted");
    assert_ne!(attempts[0]["owner"], attempts[1]["owner"]);
    assert_eq!(attempts[1]["id"], second);
    assert_eq!(attempts.as_array().unwrap().len(), 2);
    assert!(
        attempts
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["elapsed_ms"].is_number())
    );
    finish(&mut f.client(retry), "unauthorized");
    service.stop(&f);
    let record = f.record();
    assert_eq!(record["worker"]["attempts"].as_array().unwrap().len(), 2);
    redeliver(&f, 0);
    redeliver(&f, 1);
    assert_eq!(read_log(&f, "workers").len(), 2);
    assert_eq!(read_log(&f, "publications").len(), 1);
    f.calls(&ALL);
    finish(&mut f.client("tho replay --trust-local result"), "");
    f.calls(&[&ALL[..], &ALL[..3]].concat());
    println!(
        "One explicit retry, attempts {previous} and {second}, one publication. First completion superseded."
    );
}

#[test]
fn second_clean_failure_exhausts_attempts() {
    let f = project();
    mode(&f, "retryable");
    let mut owner = f.serve("");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    let first = f.wait_state(id, "retryable");
    finish(&mut f.client(first["next_action"].as_str().unwrap()), "");
    let second = f.wait_state(id, "worker_failed");
    let retry = format!(
        "tho retry --trust-local {id} {}",
        second["attempt_id"].as_str().unwrap()
    );
    finish(&mut f.client(&retry), "unauthorized");
    f.calls(&[]);
    assert_eq!(read_log(&f, "workers").len(), 2);
    owner.stop(&f);
}

fn wait_released(f: &Fixture, name: &str) {
    let file = File::open(f.root.path().join(name)).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while file.try_lock().is_err() {
        assert!(Instant::now() < until, "{name} still holds its lock");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn interrupted_acceptance_or_unknown_writer_holds_the_slot() {
    for point in [
        "worker-intent",
        "writing",
        "worker-handoff",
        "worker-transaction",
    ] {
        let f = project();

        if point == "writing" {
            mode(&f, "hold");
        }

        let mut owner = f.serve(point);
        let receipt = f.json(SUBMIT);
        let id = receipt["run_id"].as_str().unwrap();

        if point == "writing" {
            wait_for(&f, "writer.ready");
        } else {
            owner.checkpoint(point);
        }

        owner.crash();
        let status = format!("tho status {id} --json");
        let offline = f.json(&status);
        assert_eq!(offline["state"], "blocked", "{point}: {offline}");
        assert_eq!(offline["outstanding"]["step"], "worker");
        assert_eq!(offline["cleanup"], "unconfirmed");
        assert!(offline["worker"]["candidate_sha256"].is_null());
        assert_eq!(offline["worker"]["attempts"].as_array().unwrap().len(), 1);

        if point == "writing" {
            let file = File::open(f.root.path().join("writer")).unwrap();
            assert!(file.try_lock().is_err());
        }

        let mut next = f.serve("");
        assert_eq!(f.json(SUBMIT), receipt);
        finish(&mut f.client(&format!("tho attach {id}")), "");
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "cleanup unconfirmed",
        );
        finish(&mut f.client(&format!("tho cancel {id}")), "");

        if point == "writing" {
            fs::write(f.root.path().join("release"), "").unwrap();
            wait_released(&f, "writer");
        }

        finish(
            &mut f.client(&SUBMIT.replace("--out result", "--out other")),
            "slot held",
        );
        let end = f.json(&status);
        assert_eq!(end["state"], "blocked");
        assert_eq!(end["worker"], offline["worker"]);
        assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert_eq!(end["outstanding"], offline["outstanding"]);
        assert_eq!(
            read_log(&f, "workers").len(),
            usize::from(point != "worker-intent")
        );
        f.calls(&[]);
        assert!(read_log(&f, "publications").is_empty());
        assert_eq!(
            Store::open(&f.out, true)
                .unwrap()
                .journal
                .input_sha256
                .len(),
            4
        );
        next.stop(&f);
        println!(
            "{point} -> unconfirmed, slot retained, one attempt charged, no candidate or evaluator"
        );
    }
}

#[test]
fn pausing_the_writer_or_handoff_only_resumes_missing_steps() {
    for point in ["writing", "worker-handoff", "worker-accepted"] {
        let f = project();

        if point == "writing" {
            mode(&f, "hold");
        }

        let mut owner = f.serve(point);
        let receipt = f.json(SUBMIT);
        let id = receipt["run_id"].as_str().unwrap();

        if point == "writing" {
            wait_for(&f, "writer.ready");
        } else {
            owner.checkpoint(point);
        }

        finish(&mut f.client(&format!("tho pause {id}")), "");
        let pending = f.json(&format!("tho status {id} --json"));
        assert_eq!(pending["state"], "pause_pending");

        if point == "writing" {
            fs::write(f.root.path().join("release"), "").unwrap();
        } else {
            owner.release();
        }

        let paused = f.wait_state(id, "paused");
        assert_eq!(paused["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert_eq!(paused["cleanup"], "confirmed");
        assert_eq!(paused["worker"]["attempts"][0]["disposition"], "accepted");
        assert!(paused["worker"]["candidate_sha256"].is_string());
        assert_eq!(paused["required"], "version");
        f.calls(&[]);
        finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
        let end = finished(&f, &receipt);
        assert_eq!(end["worker"], paused["worker"]);
        assert_eq!(read_log(&f, "workers").len(), 1);
        owner.stop(&f);
    }
}

fn short_budget(f: &Fixture) {
    set_budget(f, 2);
}

pub(super) fn set_budget(f: &Fixture, seconds: u64) {
    let path = f.root.path().join("draft/propose.toml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, original.replace("240", &seconds.to_string())).unwrap();
}

pub(super) fn await_deadline(receipt: &Value) {
    let deadline = receipt["deadline_unix_ms"].as_u64().unwrap();
    std::thread::sleep(Duration::from_millis(
        deadline.saturating_sub(store::now_ms().unwrap()) + 20,
    ));
}

#[test]
fn cancellation_and_expiry_close_admission_and_account_for_descendants() {
    for cancel in [true, false] {
        for point in [
            "writing",
            "worker-handoff",
            "worker-accepted",
            "worker-transaction",
        ] {
            if cancel && point == "worker-transaction" {
                continue;
            }

            let f = project();

            if !cancel {
                short_budget(&f);
            }

            if point == "writing" {
                mode(&f, "descendant");
            }

            let mut owner = f.serve(point);
            let receipt = f.json(SUBMIT);
            let id = receipt["run_id"].as_str().unwrap();

            if point == "writing" {
                wait_for(&f, "descendant.ready");
            } else {
                owner.checkpoint(point);
            }

            if cancel {
                finish(&mut f.client(&format!("tho cancel {id}")), "");
            } else {
                await_deadline(&receipt);
            }

            if point != "writing" {
                owner.release();
            }

            let end = f.wait_state(id, if cancel { "cancelled" } else { "expired" });
            assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
            assert_eq!(end["cleanup"], "confirmed", "{point} {end}");
            assert_eq!(end["result"], "unresolved", "{point} {end}");
            assert_eq!(
                end["worker"]["candidate_sha256"].is_string(),
                point == "worker-accepted"
            );
            assert_eq!(
                end["publication"] == "published",
                point == "worker-accepted"
            );

            if point == "writing" {
                wait_released(&f, "descendant");
            }

            finish(
                &mut f.client(&format!("tho resume --trust-local {id}")),
                "UNRESOLVED",
            );
            assert_eq!(read_log(&f, "workers").len(), 1);
            f.calls(&[]);
            owner.stop(&f);
            println!(
                "{point} -> {}, no evaluator calls, cleanup confirmed",
                end["state"]
            );
        }
    }
}

#[test]
fn replay_checks_worker_provenance_even_with_a_fresh_record_checksum() {
    let f = project();
    let mut owner = f.serve("");
    finished(&f, &f.json(SUBMIT));
    owner.stop(&f);
    let record = f.record();

    for (path, value, expected) in [
        ("/version", json!(2), "unsupported"),
        ("/worker", Value::Null, "unsupported"),
        ("/worker/attempts", json!([]), "unsupported"),
        ("/worker/deadline_unix_ms", json!(1), "worker evidence"),
        ("/worker/attempts/0/owner", json!(""), "worker evidence"),
        ("/worker/attempts/0/usage", json!(0), "worker evidence"),
        (
            "/worker/attempts/0/completion/elapsed_ms",
            json!(999999),
            "worker evidence",
        ),
        (
            "/worker/attempts/0/id",
            json!("11111111111111111111111111111111"),
            "worker evidence",
        ),
        (
            "/worker/attempts/0/completion/status",
            json!({"exit":9}),
            "worker evidence",
        ),
        (
            "/worker/attempts/0/completion/stdout",
            json!("{}"),
            "worker evidence",
        ),
        (
            "/plan/effective/assignment/runtime",
            json!("scripted-sorted"),
            "frozen plan",
        ),
        (
            "/plan/effective/assignment/max_attempts",
            json!(3),
            "frozen plan",
        ),
        (
            "/plan/effective/assignment/revision",
            json!("HEAD"),
            "frozen plan",
        ),
        (
            "/plan/effective/assignment/question",
            json!("Different question"),
            "frozen plan",
        ),
    ] {
        let mut changed = record.clone();
        *changed.pointer_mut(path).unwrap() = value;
        f.replace_record(&changed);
        let error = refuse_before_execution(&f.out);
        assert!(error.contains(expected), "{path}: {error}");
    }

    // Changing a role and its digest cannot break the binding to the actual
    // terminal event, even though the assignment ID excludes both new roles.
    for (role, bytes) in [
        ("candidate", b"package main\nfunc other() {}" as &[u8]),
        (
            "submission.json",
            br#"{"candidate":"candidate.go","claim":"different"}"#,
        ),
    ] {
        let path = f.out.join(role);
        let before = fs::read(&path).unwrap();
        fs::write(&path, bytes).unwrap();
        let mut changed = record.clone();
        changed["input_sha256"][role] = bundle::digest(bytes).into();
        f.replace_record(&changed);
        assert!(refuse_before_execution(&f.out).contains("worker evidence"));
        fs::write(&path, before).unwrap();
    }

    f.calls(&ALL);
}

// A valid completed event and handoff for one attempt of this assignment.
pub(super) fn late_success(receipt: &Value, attempt: &str) -> (Capture, worker::Answer) {
    let candidate = include_bytes!("../../../../../../examples/dedup/sorted.go").to_vec();
    let claim = "late success";
    let event = json!({
        "assignment_id": receipt["plan_id"],
        "attempt_id": attempt,
        "result": {
            "kind": "completed",
            "claim": claim,
            "candidate_sha256": bundle::digest(&candidate)
        }
    });
    let submission = serde_json::to_vec(&bundle::Submission {
        candidate: "candidate.go".into(),
        claim: claim.into(),
    })
    .unwrap();
    let answer = worker::Answer {
        submission,
        candidate,
    };
    (success(&event.to_string()), answer)
}

#[test]
fn stale_success_cannot_fill_an_outstanding_second_attempt() {
    let f = project();
    let mut owner = f.serve("");
    mode(&f, "retryable");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    let failure = f.wait_state(id, "retryable");
    let retry = failure["next_action"].as_str().unwrap();
    finish(&mut f.client(&format!("tho pause {id}")), "");
    finish(&mut f.client(retry), "paused");
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    assert_eq!(read_log(&f, "workers").len(), 1);
    owner.stop(&f);
    let mut next = f.serve("worker-handoff");
    mode(&f, "");
    finish(&mut f.client(retry), "");
    next.checkpoint("worker-handoff");
    next.crash();

    // Delivery to the actual acceptance routine while the new intent is
    // outstanding. Neither the old ID nor the old owner may supply the answer.
    let before = fs::read(f.database()).unwrap();
    let mut saved = Store::open(&f.out, false).unwrap();
    let old = saved.journal.worker_attempts[0].clone();
    let current = saved.journal.pending_worker().unwrap().clone();
    assert_ne!(old.id, current.id);
    assert_ne!(old.owner, current.owner);

    for (instance, attempt) in [
        (&old.owner, &old.id),
        (&old.owner, &current.id),
        (&current.owner, &old.id),
    ] {
        let (capture, answer) = late_success(&receipt, attempt);
        let error = saved
            .complete_worker(
                instance,
                attempt,
                Duration::from_millis(1),
                &capture,
                &worker::Observation::default(),
                Ok(answer),
            )
            .unwrap_err();
        assert!(error.to_string().contains("stale or duplicate"));
        assert_eq!(saved.journal.pending_worker().unwrap().id, current.id);
    }

    drop(saved);
    assert_eq!(fs::read(f.database()).unwrap(), before);
    let blocked = f.json(&format!("tho status {id} --json"));
    assert_eq!(blocked["state"], "blocked");
    assert!(blocked["worker"]["candidate_sha256"].is_null());
    assert_eq!(read_log(&f, "workers").len(), 2);
    f.calls(&[]);
}

#[test]
fn completion_beyond_the_recorded_budget_settles_as_expired() {
    let f = project();
    let mut owner = f.serve("worker-handoff");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("worker-handoff");
    owner.crash();

    // The wall clock still allows acceptance, but the monotonic time charged
    // from the recorded start exceeds the budget by one millisecond. That
    // must close admission, not fail verification and strand the attempt.
    let mut saved = Store::open(&f.out, false).unwrap();
    let attempt = saved.journal.pending_worker().unwrap().clone();
    let over = saved.journal.deadline_ms - attempt.started_ms + 1;
    let (capture, answer) = late_success(&receipt, &attempt.id);
    saved
        .complete_worker(
            &attempt.owner,
            &attempt.id,
            Duration::from_millis(over),
            &capture,
            &worker::Observation::default(),
            Ok(answer),
        )
        .unwrap();
    assert_eq!(saved.journal.closed, Some(Status::Timeout));
    assert!(!saved.journal.input_sha256.contains_key("candidate"));
    drop(saved);
    let reopened = Store::open(&f.out, true).unwrap();
    let done = reopened.journal.worker_attempts[0]
        .completion
        .as_ref()
        .unwrap();
    assert_eq!(done.elapsed_ms, over);
    assert_eq!(
        done.disposition,
        worker::Disposition::Failed("worker deadline expired".into())
    );
    drop(reopened);
    let end = f.json(&format!("tho status {id} --json"));
    assert_eq!(end["state"], "expired", "{end}");
    assert!(end["worker"]["candidate_sha256"].is_null());
    f.calls(&[]);
}

#[test]
fn unrecorded_completion_keeps_the_workspace_and_releases_the_slot() {
    let f = project();
    let mut owner = f.serve("worker-handoff,worker-record");
    let receipt = f.json(SUBMIT);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("worker-handoff");
    // A reader holding its snapshot makes the owner's commit fail with
    // SQLITE_BUSY after the busy timeout. The writer has already settled and
    // handed over a valid candidate, so only the record is missing.
    let reader = Connection::open(f.database()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    let rows: i64 = reader
        .query_row("SELECT count(*) FROM inputs", [], |row| row.get(0))
        .unwrap();
    assert!(rows > 0);
    owner.release();
    owner.checkpoint("worker-record");
    drop(reader);
    owner.release();

    let end = f.wait_state(id, "worker_failed");
    assert!(
        end["latest"]
            .as_str()
            .unwrap()
            .contains("worker result could not be recorded"),
        "{end}"
    );
    assert_eq!(end["cleanup"], "confirmed");
    assert!(end["worker"]["candidate_sha256"].is_null());
    let kept: Vec<_> = fs::read_dir(f.root.path().join(".result.tho"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("assignment.json").is_file())
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");

    for name in ["candidate.go", "worker.stdout", "worker.stderr"] {
        assert!(kept[0].join(name).is_file(), "{name} missing");
    }

    f.calls(&[]);
    // The settled failure no longer holds the managed slot.
    let next = f.json(&SUBMIT.replace("--out result", "--out next"));
    owner.checkpoint("worker-handoff");
    owner.release();
    finished(&f, &next);
    owner.stop(&f);
}

#[test]
fn damaged_accepted_candidate_blocks_recovery_before_launch() {
    let f = project();
    let mut owner = f.serve("worker-accepted");
    let receipt = f.json(SUBMIT);
    owner.checkpoint("worker-accepted");
    owner.crash();
    let id = receipt["run_id"].as_str().unwrap();
    Connection::open(f.database())
        .unwrap()
        .execute(
            "UPDATE inputs SET data=? WHERE name='candidate'",
            [b"changed" as &[u8]],
        )
        .unwrap();
    let mut next = f.serve("");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "candidate checksum mismatch",
    );
    finish(
        &mut f.client(&SUBMIT.replace("--out result", "--out other")),
        "cannot account",
    );
    assert_eq!(read_log(&f, "workers").len(), 1);
    f.calls(&[]);
    next.stop(&f);
}
