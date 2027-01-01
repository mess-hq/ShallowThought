//! A committed choice is durable. The authority to launch a new
//! provider process is held only by the live owner.

use super::super::super::lifecycle::grants;
use super::*;
use crate::experiment::investigation::research::Disposition;

#[test]
fn an_older_observer_refuses_before_reading_adaptive_turns() {
    let f = adaptive();
    let mut owner = f.serve("");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "finished");
    assert_eq!(view["turns"][1]["charge"]["role"], "director");

    let status = format!("tho status {id} --json");
    finish(
        f.client(&status).env("THO_TEST_OLD_PROTOCOL", "1"),
        "cannot verify the existing owner",
    );
    assert!(owner.0.try_wait().unwrap().is_none());
    assert_eq!(f.json(&status), view);
    owner.stop(&f);
    f.calls(PATH);
}

#[test]
fn cold_resume_spends_only_the_committed_pair_then_rebuilds_the_next_handoff() {
    for stage in [2, 3, 4] {
        let f = adaptive();
        let point = format!("research-committed-{stage}");
        let mut owner = f.serve(&point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(&point);
        let before = f.snapshot();
        owner.crash();

        let count = [7, 10, 11][stage - 2];
        f.calls(&PATH[..count]);
        let root = f.root.path();
        fs::remove_dir_all(root.join("source")).unwrap();
        let cold = f.json(&format!("tho status {id} --json"));
        assert_eq!(cold["service_health"], "offline");
        assert_eq!(before["turns"], cold["turns"]);
        assert_eq!(before["finding"], cold["finding"]);

        if stage == 4 {
            // The newly admitted rival has earned no prediction credit.
            assert_eq!(cold["finding"]["survivors"], json!(["first"]));
            assert!(cold["finding"]["contradicted_by"].get("new").is_none());
            fs::remove_file(root.join("operator.toml")).unwrap();
            fs::remove_file(root.join("research-double")).unwrap();
        }

        let mut fresh = f.serve("");
        let local = format!("tho resume --trust-local {id}");

        if stage != 3 {
            if stage == 2 {
                finish(&mut f.client(&grants(id)), "unstarted research");
            }

            finish(&mut f.client(&local), "");
        }

        if stage != 4 {
            let resting = if stage == 2 { "paused" } else { "interrupted" };
            let paused = f.wait_state(id, resting);
            let pending = if stage == 2 { "direct" } else { "rival" };
            assert_eq!(paused["finding"]["pending_research"], pending);
            assert_eq!(paused["deadline_unix_ms"], receipt["deadline_unix_ms"]);
            assert_eq!(paused["turns"], before["turns"]);
            finish(&mut f.client(&local), "unstarted research");
            finish(
                &mut f.client(&grants(id).replace("--trust-local ", "")),
                "unstarted assignment",
            );
            let file = root.join("operator.toml");
            fs::write(&file, OPERATOR.replace("test-model", "other")).unwrap();
            finish(&mut f.client(&grants(id)), "requires the matching");
            fs::write(&file, OPERATOR).unwrap();
            f.calls(&PATH[..if stage == 2 { 9 } else { 10 }]);
            finish(&mut f.client(&grants(id)), "");
        }

        let final_view = f.wait_state(id, "finished");

        for key in ["run_id", "plan_id", "deadline_unix_ms"] {
            assert_eq!(final_view[key], before[key]);
        }

        assert!(
            final_view["turns"]
                .as_array()
                .unwrap()
                .starts_with(before["turns"].as_array().unwrap())
        );
        assert_eq!(final_view["finding"]["survivors"], json!(["first"]));
        assert_eq!(
            final_view["turns"][2]["request"]["history"]["observations"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(final_view["turns"][3]["charge"]["attempt"], 2);
        finish(&mut f.client(&local), "");
        fresh.stop(&f);
        f.calls(PATH);
        verification::check_views(&f.out);
    }
}

#[test]
fn uncertain_intent_or_delivery_prevents_another_dispatch_or_a_new_run() {
    for (point, index, count) in [
        ("research-intent-2", 1, 6),
        ("research-handoff-3", 2, 10),
        ("research-handoff-4", 3, 11),
    ] {
        let f = adaptive();
        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);
        owner.crash();
        let mut fresh = f.serve("");
        let before = f.wait_state(id, "blocked");
        let turn = &before["turns"][index];
        assert_eq!(turn["id"], before["outstanding"]["id"]);
        assert!(turn["completion"].is_null());
        assert_eq!(turn["charge"]["attempt"], if index == 1 { 1 } else { 2 });
        finish(&mut f.client(&grants(id)), "cleanup unconfirmed");
        finish(
            &mut f.client(&args(&f).replace("--out result", "--out other --detach")),
            "slot held",
        );
        assert_eq!(f.snapshot()["turns"], before["turns"]);
        fresh.stop(&f);
        f.calls(&PATH[..count]);
    }
}

#[test]
fn cancelled_late_stale_and_duplicate_director_replies_cannot_release_work() {
    for cancelled in [true, false] {
        let f = adaptive();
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
            let mut stale = pending.clone();
            stale.request_id = spent.request_id.clone();
            let request = json!(pending.request);
            let mut answer = direction("test_existing", &["start", "left"]);
            answer["parent"] = request["history"]["parent"].clone();
            let valid = Disposition::check(answer.to_string(), &pending.request);
            assert!(matches!(valid, Disposition::Accepted { .. }));

            let complete = |store: &mut Store, turn, seconds| {
                store.complete_research(
                    turn,
                    Duration::from_secs(seconds),
                    None,
                    Status::Exit(0),
                    Default::default(),
                    valid.clone(),
                )
            };

            assert!(complete(&mut store, &spent, 0).is_err());
            assert!(complete(&mut store, &stale, 0).is_err());
            complete(&mut store, &pending, 301).unwrap();
            assert!(complete(&mut store, &pending, 0).is_err());
            assert!(store.begin(Step::ChallengeBaseline).is_err());
            drop(store);
            let mut fresh = f.serve("");
            f.wait_state(id, "expired");
            fresh.stop(&f);
        }

        let view = f.snapshot();
        assert_eq!(view["finding"]["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(view["result"], "unresolved");
        assert_eq!(view["finding"]["correctness"], "rejected");
        assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert_eq!(
            view["turns"][1]["completion"]["disposition"],
            if cancelled { "cancelled" } else { "expired" }
        );
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(&PATH[..7]);
    }
}

#[test]
fn a_challenge_grant_cannot_start_an_adaptive_plan() {
    let f = adaptive();
    let path = f.root.path().join("source/choose.toml");
    let policy = fs::read_to_string(&path).unwrap();
    fs::write(&path, policy.replace("adaptive-v1", "challenge-v1")).unwrap();
    let old = args(&f);
    fs::write(&path, policy).unwrap();
    let current = args(&f);
    assert_ne!(old, current);
    let mut owner = f.serve("");
    finish(&mut f.client(&old), "matching investigation plan ID");
    finish(
        &mut f.client(&current.replace("--allow-provider codex ", "")),
        "--allow-provider",
    );
    assert!(!f.database().exists());
    owner.stop(&f);
    f.calls(&[]);
}

#[test]
fn a_replaced_executable_cannot_take_the_remaining_rival_turn() {
    let f = adaptive();
    let point = "research-committed-3";
    let mut owner = f.serve(point);
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint(point);
    owner.crash();
    let cli = f.root.path().join("research-double");
    fs::OpenOptions::new()
        .append(true)
        .open(cli)
        .unwrap()
        .write_all(b"\n# changed installation\n")
        .unwrap();
    let mut fresh = f.serve("");
    finish(&mut f.client(&grants(id)), "requires the matching");
    let interrupted = f.wait_state(id, "interrupted");
    assert_eq!(interrupted["finding"]["pending_research"], "rival");
    fresh.stop(&f);
    f.calls(&PATH[..10]);
}
