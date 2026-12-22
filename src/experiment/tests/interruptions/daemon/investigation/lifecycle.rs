use super::*;

const FIRST: &[&str] = &["version", "original start", "narrow start"];
const BOTH: &[&str] = &[
    "version",
    "original start",
    "narrow start",
    "original left",
    "narrow left",
];

#[test]
fn restart_keeps_parent_choice_and_deadline_and_only_runs_the_frozen_follow_up() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("selected");
    let receipt = submit(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("selected");
    let before = f.snapshot();
    f.calls(FIRST);
    assert_eq!(before["required"], "follow-up-baseline");
    assert_eq!(before["finding"]["selection"]["probe"], "left");
    assert!(before["outstanding"].is_null());
    owner.crash();
    fs::remove_dir_all(f.root.path().join("source")).unwrap();
    let snapshot = f.json(&format!("tho status {id} --json"));
    assert_eq!(snapshot["service_health"], "offline");
    assert_eq!(snapshot["finding"], before["finding"]);
    let mut fresh = f.serve("");
    finish(&mut f.client(&format!("tho attach {id}")), "");
    finish(&mut f.client(&format!("tho resume {id}")), "--trust-local");
    finish(
        &mut f.client(&format!(
            "tho resume --trust-local --candidate-sha256 {} {id}",
            "0".repeat(64)
        )),
        "live assignment",
    );
    f.calls(FIRST);
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let after = f.wait_state(id, "finished");

    for key in ["deadline_unix_ms", "run_id", "plan_id"] {
        assert_eq!(after[key], receipt[key]);
    }

    assert_eq!(
        after["finding"]["selection"],
        before["finding"]["selection"]
    );
    assert_eq!(
        after["finding"]["observations"][0],
        before["finding"]["observations"][0]
    );
    assert_eq!(
        &after["completed"].as_array().unwrap()[..3],
        before["completed"].as_array().unwrap()
    );
    assert_eq!(after["result"], "rejected");
    let record = f.record();
    let saved = Store::open(&f.out, true).unwrap();
    let start = saved.journal.investigation_start().unwrap();
    assert_eq!(record["investigation"]["started_unix_ms"], start);
    assert_eq!(
        record["investigation"]["deadline_unix_ms"],
        receipt["deadline_unix_ms"]
    );
    assert_eq!(receipt["deadline_unix_ms"], start + 300_000);

    for (i, attempt) in saved.journal.completed.iter().enumerate() {
        assert_eq!(
            record["attempts"][i]["started_unix_ms"],
            attempt.intent.started_ms
        );
    }

    drop(saved);
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    f.calls(BOTH);
    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
    fresh.stop(&f);
}

#[test]
fn pause_cancel_and_expiry_close_admission_between_experiments() {
    for action in ["resume", "cancel", "expire"] {
        let f = project("narrow", CAMPAIGN);
        let mut owner = f.serve("selected");
        let receipt = submit(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("selected");
        finish(&mut f.client(&format!("tho pause {id}")), "");
        owner.release();
        let paused = f.wait_state(id, "paused");
        assert!(paused["outstanding"].is_null());
        f.calls(FIRST);

        if action == "resume" {
            finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
            let end = f.wait_state(id, "finished");
            assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
            f.calls(BOTH);
            owner.stop(&f);
            continue;
        }

        let (state, reason) = if action == "cancel" {
            finish(&mut f.client(&format!("tho cancel {id}")), "");
            ("cancelled", "cancelled")
        } else {
            owner.stop(&f);
            f.expire();
            owner = f.serve("");
            ("expired", "deadline_expired")
        };

        let end = f.wait_state(id, state);
        assert_eq!(end["result"], "unresolved");
        assert_eq!(end["finding"]["correctness"], "rejected");
        assert_eq!(end["finding"]["stop_reason"], reason);
        assert_eq!(end["finding"]["selection"], paused["finding"]["selection"]);
        assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 3);
        verify(&f.out, true).unwrap();
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(FIRST);
        owner.stop(&f);
    }
}

#[test]
fn cancelling_after_the_second_baseline_never_starts_its_candidate() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("follow-up-baseline");
    let receipt = submit(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("follow-up-baseline");
    let selected = f.snapshot();
    assert_eq!(selected["required"], "follow-up-candidate");
    assert!(selected["outstanding"].is_null());
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    owner.release();
    let end = f.wait_state(id, "cancelled");
    assert_eq!(end["result"], "unresolved");
    assert_eq!(end["finding"]["stop_reason"], "cancelled");
    assert_eq!(end["finding"]["correctness"], "rejected");
    assert_eq!(
        end["finding"]["observations"],
        selected["finding"]["observations"]
    );
    assert_eq!(end["completed"], selected["completed"]);
    assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 4);
    verify(&f.out, false).unwrap();
    f.calls(&BOTH[..4]);
    owner.stop(&f);
}

#[test]
fn a_late_first_result_cannot_replace_a_committed_choice_or_a_new_intent() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("selected");
    submit(&f);
    owner.checkpoint("selected");
    owner.crash();
    let mut store = Store::open(&f.out, false).unwrap();
    let approved = store.journal.selection.clone().unwrap();
    let first = store.journal.completed[2].intent.id.clone();
    let late = success(r#"[{"name":"start","actual":[12],"after":[1]}]"#);
    assert!(
        store
            .complete(&first, Duration::ZERO, late.clone())
            .is_err()
    );
    assert!(store.begin(Step::BaselineTime).is_err());
    assert!(store.begin(Step::FollowUpCandidate).is_err());
    let next = store.begin(Step::FollowUpBaseline).unwrap();
    assert!(store.complete(&first, Duration::ZERO, late).is_err());
    drop(store);
    let saved = Store::open(&f.out, true).unwrap();
    assert_eq!(saved.journal.pending.unwrap().id, next);
    assert_eq!(saved.journal.selection.unwrap(), approved);
    assert_eq!(saved.journal.completed.len(), 3);
    f.calls(FIRST);
}

#[test]
fn direct_admission_cannot_skip_the_evidence_or_controls() {
    for (scenario, point, step) in [
        ("broken", "baseline", Step::Candidate),
        (
            "broken-second",
            "follow-up-baseline",
            Step::FollowUpCandidate,
        ),
        ("decisive", "candidate", Step::FollowUpBaseline),
        ("cancel", "selected", Step::FollowUpBaseline),
        ("pause", "selected", Step::FollowUpBaseline),
        ("expire", "selected", Step::FollowUpBaseline),
        ("redirect", "selected", Step::FollowUpBaseline),
    ] {
        let candidate = if scenario == "decisive" {
            "same"
        } else {
            "narrow"
        };

        let f = project(candidate, CAMPAIGN);

        if scenario.starts_with("broken") {
            File::create(f.root.path().join(scenario)).unwrap();
        }

        let mut owner = f.serve(point);
        let receipt = submit(&f);
        owner.checkpoint(point);

        if matches!(scenario, "cancel" | "pause") {
            let id = receipt["run_id"].as_str().unwrap();
            finish(&mut f.client(&format!("tho {scenario} {id}")), "");
        }

        owner.crash();

        if scenario == "expire" {
            f.expire();
        }

        let mut store = Store::open(&f.out, false).unwrap();

        if scenario == "redirect" {
            store.journal.selection.as_mut().unwrap().probe = "right".into();
        }

        let before = fs::read(f.database()).unwrap();
        assert!(store.begin(step).is_err(), "{scenario}");
        assert!(store.journal.pending.is_none());
        drop(store);
        assert_eq!(fs::read(f.database()).unwrap(), before);
    }
}

#[test]
fn unknown_follow_up_launch_blocks_recovery_and_the_slot_even_after_cancellation() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("follow-up-intent");
    let receipt = submit(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("follow-up-intent");
    owner.crash();
    let snapshot = f.snapshot();
    assert_eq!(snapshot["state"], "blocked");
    assert_eq!(snapshot["outstanding"]["step"], "follow-up-baseline");
    let mut fresh = f.serve("");
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "completion unknown",
    );
    finish(&mut f.client(&SUBMIT.replace("result", "another")), "busy");
    assert_eq!(f.snapshot()["outstanding"], snapshot["outstanding"]);
    assert!(!f.out.exists());
    f.calls(FIRST);
    fresh.stop(&f);
}

#[test]
fn a_resealed_journal_cannot_replace_the_choice_parent_or_budget() {
    for change in [
        "probe",
        "parent",
        "approval",
        "missing",
        "deadline",
        "start",
        "admission",
    ] {
        let f = project("narrow", CAMPAIGN);
        let mut owner = f.serve("selected");
        let receipt = submit(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("selected");
        owner.crash();
        let mut store = Store::open(&f.out, false).unwrap();
        let journal = &mut store.journal;

        match change {
            "probe" => journal.selection.as_mut().unwrap().probe = "right".into(),
            "parent" => journal.selection.as_mut().unwrap().parent = "other".into(),
            "approval" => journal.approved_plan_id = None,
            "deadline" => journal.deadline_ms += 1,
            "start" => journal.started_ms = None,
            "admission" => journal.completed[2].intent.started_ms = journal.deadline_ms,
            _ => journal.selection = None,
        }

        store.save().unwrap();
        drop(store);
        let mut fresh = f.serve("");

        for command in [
            format!("tho status {id}"),
            format!("tho resume --trust-local {id}"),
        ] {
            let output = f.client(&command).output().unwrap();
            assert!(!output.status.success(), "{change} {output:?}");
        }

        assert!(!f.out.exists());
        f.calls(FIRST);
        fresh.stop(&f);
    }
}

#[test]
fn a_repeated_key_in_the_private_journal_blocks_continuation() {
    for (map, entry) in [
        (r#""input":[2],"predictions":{"#, r#""local":[50]"#),
        (r#""plain":{"#, r#""right":[77]"#),
        (r#""input_sha256":{"#, r#""baseline":"changed""#),
    ] {
        let f = project("narrow", CAMPAIGN);
        let mut owner = f.serve("selected");
        let receipt = submit(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("selected");
        owner.crash();
        f.rewrite_journal(|journal| repeat_key(journal, map, entry));
        let before = fs::read(f.database()).unwrap();
        let mut fresh = f.serve("");

        for command in ["status", "resume --trust-local"] {
            finish(
                &mut f.client(&format!("tho {command} {id}")),
                "repeated key",
            );
        }

        assert_eq!(fs::read(f.database()).unwrap(), before);
        assert!(!f.out.exists());
        f.calls(FIRST);
        fresh.stop(&f);
    }
}

#[test]
fn pending_admission_must_also_be_within_the_original_budget() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("follow-up-intent");
    submit(&f);
    owner.checkpoint("follow-up-intent");
    owner.crash();
    let mut store = Store::open(&f.out, false).unwrap();
    store.journal.pending.as_mut().unwrap().started_ms = store.journal.deadline_ms;
    store.save().unwrap();
    drop(store);
    assert!(Store::open(&f.out, true).is_err());
    f.calls(FIRST);
}
