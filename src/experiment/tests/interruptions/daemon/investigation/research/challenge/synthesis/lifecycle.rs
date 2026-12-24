//! Kill the owner at each side of the irreversible transitions. A fresh
//! process sees only the committed database and the independent call log.

use super::*;
use crate::experiment::investigation::synthesis::Disposition;
use crate::experiment::tests::interruptions::daemon::investigation::research::lifecycle::grants;

fn once(f: &Fixture) {
    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
}

#[test]
fn a_final_finding_can_publish_locally_or_take_a_fresh_matching_grant() {
    for authorized in [true, false] {
        let f = enabled();
        let mut owner = f.serve("synthesis-ready");
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("synthesis-ready");
        let before = f.snapshot();
        assert_eq!(before["result"], "rejected");
        assert_eq!(before["synthesis"]["state"], "ready");
        assert_eq!(before["required"], "synthesis");
        assert_eq!(before["finding"]["survivors"], json!(["rival"]));
        owner.crash();
        let root = f.root.path();
        fs::remove_dir_all(root.join("source")).unwrap();
        let operator = root.join("operator.toml");

        if !authorized {
            fs::remove_file(root.join("research-double")).unwrap();
            fs::remove_file(&operator).unwrap();
        }

        let offline = f.json(&format!("tho status {id} --json"));
        assert_eq!(offline["finding"], before["finding"]);
        assert!(
            offline["next_action"]
                .as_str()
                .unwrap()
                .contains("--allow-provider")
        );
        let mut fresh = f.serve("");
        let pending = f.wait_state(id, "interrupted");
        assert_eq!(pending["synthesis"], before["synthesis"]);
        f.calls(CALLS);

        if authorized {
            fs::write(&operator, OPERATOR.replace("test-model", "other")).unwrap();
            finish(&mut f.client(&grants(id)), "requires the matching");
            f.calls(CALLS);
            fs::write(&operator, OPERATOR).unwrap();
            finish(&mut f.client(&grants(id)), "");
        } else {
            finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
        }

        let after = f.wait_state(id, "finished");
        fresh.stop(&f);

        for key in [
            "finding",
            "turns",
            "run_id",
            "deadline_unix_ms",
            "plan_id",
            "completed",
            "result",
        ] {
            assert_eq!(before[key], after[key]);
        }

        if authorized {
            assert!(
                attempt(&after)["completion"]["disposition"]
                    .get("accepted")
                    .is_some()
            );
            all_calls(&f);
        } else {
            assert!(summary(&f).contains("local-only resume"));
            f.calls(CALLS);
        }

        verification::check_views(&f.out);
        once(&f);
    }
}

#[test]
fn an_uncertain_launch_keeps_the_finding_visible_and_never_redispatches() {
    for point in ["synthesis-intent", "synthesis-handoff"] {
        let f = enabled();
        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);
        let before = f.snapshot();
        assert_eq!(before["state"], "synthesizing");
        assert_eq!(before["required"], "synthesis");
        assert_eq!(before["outstanding"]["id"], attempt(&before)["id"]);
        assert_eq!(before["outstanding"]["step"], "synthesis");
        assert_eq!(before["result"], "rejected");
        assert!(
            before["latest"]
                .as_str()
                .unwrap()
                .contains("experiments finished")
        );
        owner.crash();
        let mut fresh = f.serve("");
        let blocked = f.wait_state(id, "blocked");
        assert_eq!(blocked["cleanup"], "unconfirmed");
        assert_eq!(blocked["finding"], before["finding"]);
        assert_eq!(attempt(&blocked), attempt(&before));
        assert_eq!(blocked["result"], "rejected");
        assert!(
            blocked["next_action"]
                .as_str()
                .unwrap()
                .contains("cleanup unconfirmed")
        );
        finish(&mut f.client(&grants(id)), "cleanup unconfirmed");
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "cleanup unconfirmed",
        );
        finish(
            &mut f.client(&args(&f).replace("--out result", "--out another --detach")),
            "slot held",
        );
        fresh.stop(&f);
        assert!(!f.out.exists());

        if point == "synthesis-intent" {
            f.calls(CALLS);
        } else {
            all_calls(&f);
        }
    }
}

#[test]
fn settlement_or_publication_interruption_needs_no_more_calls() {
    for point in ["synthesis-committed", "prepared", "rename"] {
        let f = enabled();
        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);
        let before = f.snapshot();
        owner.crash();
        all_calls(&f);
        fs::remove_dir_all(f.root.path().join("source")).unwrap();
        fs::remove_file(f.root.path().join("research-double")).unwrap();
        fs::remove_file(f.root.path().join("operator.toml")).unwrap();
        let mut fresh = f.serve("");
        let after = f.wait_state(id, "finished");

        for key in [
            "synthesis",
            "finding",
            "turns",
            "completed",
            "result",
            "deadline_unix_ms",
        ] {
            assert_eq!(after[key], before[key]);
        }

        finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
        fresh.stop(&f);
        verification::check_views(&f.out);
        once(&f);
        all_calls(&f);
    }
}

fn settle_late(f: &Fixture) {
    let mut store = Store::open(&f.out, false).unwrap();
    let current = store.journal.pending_synthesis().unwrap().clone();
    let mut stale = current.clone();
    stale.owner = "other-owner".into();

    let complete = |s: &mut Store, attempt| {
        s.complete_synthesis(
            attempt,
            Duration::from_secs(60),
            None,
            Status::Exit(0),
            Default::default(),
            Disposition::Accepted { reply: "{}".into() },
        )
    };

    assert!(complete(&mut store, &stale).is_err());
    complete(&mut store, &current).unwrap();
    assert!(complete(&mut store, &current).is_err());
    assert!(store.begin(Step::Candidate).is_err());
    drop(store);
}

#[test]
fn cancellation_and_expiry_only_close_the_final_worker() {
    for cancel in [true, false] {
        let f = enabled();
        let mut owner = f.serve("synthesis-handoff");
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("synthesis-handoff");
        let before = f.snapshot();
        let pending = attempt(&before);
        let cap = pending["deadline_unix_ms"].as_u64().unwrap()
            - pending["started_unix_ms"].as_u64().unwrap();
        assert_eq!(cap, 60_000);

        if cancel {
            finish(&mut f.client(&format!("tho cancel {id}")), "");
            owner.release();
            f.wait_state(id, "finished");
            owner.stop(&f);
        } else {
            owner.crash();
            settle_late(&f);
            let mut fresh = f.serve("");
            f.wait_state(id, "finished");
            fresh.stop(&f);
        }

        let view = f.snapshot();
        let done = &attempt(&view)["completion"];
        assert_eq!(done["status"], json!({"exit":0}));

        if cancel {
            assert_eq!(done["observation"]["usage"]["output_tokens"], 76);
        }

        assert_eq!(
            done["disposition"],
            if cancel { "cancelled" } else { "expired" }
        );
        assert_eq!(view["finding"], before["finding"]);
        assert_eq!(view["result"], "rejected");
        assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        assert!(summary(&f).contains("Worker claim"));
        assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
        once(&f);
        all_calls(&f);
    }
}
