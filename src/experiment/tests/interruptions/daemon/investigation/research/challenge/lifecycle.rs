//! Resume can cross a local pair but cannot spend a grant from a lost owner.

use super::super::lifecycle::grants;
use super::*;
use crate::experiment::investigation::research::Disposition;

#[test]
fn local_resume_finishes_the_committed_pair_and_pauses_at_the_next_worker() {
    for (stage, required, probe, next, count) in [
        (1, "follow-up-baseline", "left", "challenge", 6),
        (2, "challenge-baseline", "right", "reopen", 9),
    ] {
        let f = lab();
        let point = format!("research-committed-{stage}");
        let mut owner = f.serve(&point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(&point);
        let before = f.snapshot();
        assert_eq!(before["required"], required);
        assert!(
            before["latest"]
                .as_str()
                .unwrap()
                .contains(&format!("selected {probe}"))
        );
        assert!(before["latest"].as_str().unwrap().contains(required));
        assert_eq!(before["step"], "research");
        assert_eq!(before["attempt_id"], before["turns"][stage - 1]["id"]);
        owner.crash();
        f.calls(&CALLS[..count - 2]);
        fs::remove_dir_all(f.root.path().join("source")).unwrap();
        let mut fresh = f.serve("");
        finish(&mut f.client(&grants(id)), "unstarted research");
        let local = format!("tho resume --trust-local {id}");
        finish(&mut f.client(&local), "");
        let paused = f.wait_state(id, "paused");
        assert_eq!(paused["required"], "research");
        assert_eq!(paused["finding"]["pending_research"], next);
        assert_eq!(paused["turns"], before["turns"]);
        assert!(
            paused["next_action"]
                .as_str()
                .unwrap()
                .contains("--allow-provider")
        );
        assert_eq!(paused["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        finish(&mut f.client(&local), "unstarted research");
        finish(
            &mut f.client(&grants(id).replace("--trust-local ", "")),
            "unstarted assignment",
        );
        let operator = f.root.path().join("operator.toml");
        fs::write(&operator, OPERATOR.replace("test-model", "other")).unwrap();
        finish(&mut f.client(&grants(id)), "requires the matching");
        fs::write(&operator, OPERATOR).unwrap();
        f.calls(&CALLS[..count]);
        finish(&mut f.client(&grants(id)), "");
        let final_view = f.wait_state(id, "finished");
        assert_eq!(final_view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert_eq!(final_view["finding"]["survivors"], json!(["rival"]));
        fresh.stop(&f);
        f.calls(CALLS);
    }
}

#[test]
fn one_local_pair_remains_after_the_last_choice_even_without_the_worker() {
    let f = lab();
    let mut owner = f.serve("research-committed-3");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("research-committed-3");
    let before = f.snapshot();
    assert_eq!(before["required"], "reopen-baseline");
    assert_eq!(
        before["latest"],
        "research selected tail after right, reopen-baseline pending"
    );
    owner.crash();
    let root = f.root.path();
    fs::remove_dir_all(root.join("source")).unwrap();
    fs::remove_file(root.join("research-double")).unwrap();
    fs::remove_file(root.join("operator.toml")).unwrap();
    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["turns"], before["turns"]);
    assert!(
        !offline["next_action"]
            .as_str()
            .unwrap()
            .contains("provider")
    );
    f.calls(&CALLS[..10]);
    let mut fresh = f.serve("");
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let after = f.wait_state(id, "finished");

    for key in ["deadline_unix_ms", "run_id", "plan_id", "turns"] {
        assert_eq!(before[key], after[key]);
    }

    assert_eq!(
        before["finding"]["decisions"],
        after["finding"]["decisions"]
    );
    assert_eq!(after["finding"]["survivors"], json!(["rival"]));
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    fresh.stop(&f);
    assert_eq!(
        fs::read_to_string(root.join("publications")).unwrap(),
        "published\n"
    );
    f.calls(CALLS);
}

#[test]
fn an_uncertain_challenge_intent_holds_the_slot_even_past_expiry() {
    let f = lab();
    let path = f.root.path().join("source/choose.toml");
    let plan = fs::read_to_string(&path)
        .unwrap()
        .replace("version = 1", "version = 1\nbudget_seconds = 5");
    fs::write(path, plan).unwrap();
    let point = "research-intent-2";
    let mut owner = f.serve(point);
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint(point);
    owner.crash();
    let mut fresh = f.serve("");
    let before = f.wait_state(id, "blocked");
    assert_eq!(before["turns"][1]["id"], before["outstanding"]["id"]);
    assert!(before["turns"][1]["completion"].is_null());
    finish(&mut f.client(&grants(id)), "cleanup unconfirmed");
    std::thread::sleep(Duration::from_millis(
        before["remaining_ms"].as_u64().unwrap() + 50,
    ));
    let expired = f.snapshot();
    assert_eq!(expired["state"], "blocked");
    assert_eq!(expired["cleanup"], "unconfirmed");
    assert_eq!(expired["remaining_ms"], 0);
    assert_eq!(expired["turns"], before["turns"]);
    finish(&mut f.client(&grants(id)), "cleanup unconfirmed");
    finish(
        &mut f.client(&args(&f).replace("--out result", "--out another --detach")),
        "slot held",
    );
    assert!(!f.out.exists());
    f.calls(&CALLS[..6]);
    fresh.stop(&f);
}

#[test]
fn cancellation_or_late_results_cannot_install_a_second_decision() {
    for cancelled in [true, false] {
        let f = lab();
        let point = "research-handoff-2";
        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);

        if cancelled {
            finish(&mut f.client(&format!("tho cancel {id}")), "");
            owner.release();
            f.wait_state(id, "cancelled");
            owner.stop(&f);
        } else {
            owner.crash();
            let mut store = Store::open(&f.out, false).unwrap();
            let spent = store.journal.turns[0].clone();
            let pending = store.journal.turns[1].clone();

            let complete = |s: &mut Store, turn| {
                s.complete_research(
                    turn,
                    Duration::from_secs(301),
                    None,
                    Status::Exit(0),
                    Default::default(),
                    Disposition::Accepted {
                        answer: "{}".into(),
                    },
                )
            };

            assert!(complete(&mut store, &spent).is_err());
            complete(&mut store, &pending).unwrap();
            assert!(complete(&mut store, &pending).is_err());
            assert!(store.begin(Step::ChallengeBaseline).is_err());
            drop(store);
            let mut fresh = f.serve("");
            f.wait_state(id, "expired");
            fresh.stop(&f);
        }

        let result = f.snapshot();
        assert_eq!(result["finding"]["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(result["result"], "unresolved");
        assert_eq!(result["finding"]["correctness"], "rejected");
        let text = summary(&f);
        assert!(text.contains("Result      UNRESOLVED") && text.contains("Candidate   REJECTED"));
        assert!(text.contains("Replay      REFUSED") && text.contains("2 worker attempts"));
        assert!(text.contains("Research    INCOMPLETE   challenge:"));
        assert!(text.contains(if cancelled {
            "cancelled"
        } else {
            "deadline expired"
        }));
        assert_eq!(result["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert_eq!(
            result["turns"][1]["completion"]["disposition"],
            if cancelled { "cancelled" } else { "expired" }
        );
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(&CALLS[..7]);
    }
}

#[test]
fn single_turn_approval_and_missing_grants_never_start_a_challenge_campaign() {
    let f = lab();
    let campaign = f.root.path().join("source/choose.toml");
    let challenge = fs::read_to_string(&campaign).unwrap();
    fs::write(&campaign, challenge.replace("policy = 'challenge-v1'", "")).unwrap();
    let old = args(&f);
    fs::write(&campaign, challenge).unwrap();
    let current = args(&f);
    assert_ne!(old, current);
    let mut owner = f.serve("");
    finish(&mut f.client(&old), "matching investigation plan ID");
    finish(
        &mut f.client(&current.replace("--allow-provider codex ", "")),
        "--allow-provider",
    );
    assert!(!f.database().exists());
    f.calls(&[]);
    owner.stop(&f);
}
