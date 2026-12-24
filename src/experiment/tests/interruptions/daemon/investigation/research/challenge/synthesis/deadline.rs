//! The last verified pair closes the assessment. Later timeouts and
//! cancellation may close the optional attempt only.

use super::*;

fn limited(seconds: usize) -> Fixture {
    let f = enabled();
    let path = f.root.path().join("source/choose.toml");
    let campaign = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        campaign.replace(
            "version = 1",
            &format!("version = 1\nbudget_seconds = {seconds}"),
        ),
    )
    .unwrap();
    f
}

#[test]
fn downtime_uses_the_original_budget_and_expiry_needs_no_grant() {
    let f = limited(8);
    let mut owner = f.serve("synthesis-ready");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("synthesis-ready");
    let before = f.snapshot();
    owner.crash();
    std::thread::sleep(Duration::from_millis(
        before["remaining_ms"].as_u64().unwrap() + 50,
    ));
    let mut fresh = f.serve("");
    let after = f.wait_state(id, "finished");
    fresh.stop(&f);
    assert_eq!(after["finding"], before["finding"]);
    assert_eq!(after["result"], "rejected");
    assert_eq!(after["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(after["synthesis"]["state"]["skipped"]["reason"], "expired");
    assert!(summary(&f).contains("skipped, no time remaining"));
    assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
    f.calls(CALLS);
}

#[test]
fn synthesis_borrows_only_the_remaining_time() {
    let f = limited(30);
    let view = completed(&f);
    let turn = attempt(&view);
    assert_eq!(turn["deadline_unix_ms"], view["deadline_unix_ms"]);
    assert!(
        turn["started_unix_ms"].as_u64().unwrap() + 30_000
            > view["deadline_unix_ms"].as_u64().unwrap()
    );
    all_calls(&f);
}

#[test]
fn expiry_before_the_final_test_still_refuses_replay() {
    let f = enabled();
    let mut owner = f.serve("research-handoff-2");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("research-handoff-2");
    owner.crash();
    let mut store = Store::open(&f.out, false).unwrap();
    let turn = store.journal.pending_research().unwrap().clone();
    store
        .complete_research(
            &turn,
            Duration::from_secs(301),
            None,
            Status::Exit(0),
            Default::default(),
            crate::experiment::investigation::research::Disposition::Accepted {
                answer: "{}".into(),
            },
        )
        .unwrap();
    drop(store);
    let mut fresh = f.serve("");
    let after = f.wait_state(id, "expired");
    fresh.stop(&f);
    assert_eq!(after["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(after["result"], "unresolved");
    assert_eq!(
        after["synthesis"]["state"]["skipped"]["reason"],
        "unresolved"
    );
    assert_eq!(after["turns"][1]["completion"]["disposition"], "expired");
    assert!(summary(&f).contains("Replay      REFUSED"));
    assert!(refuse_before_execution(&f.out).contains("saved run"));
    f.calls(&CALLS[..7]);
}

#[test]
fn cancellation_before_and_after_the_last_test_have_different_effects() {
    for final_result in [true, false] {
        let f = enabled();

        let point = if final_result {
            "synthesis-ready"
        } else {
            "research-handoff-2"
        };

        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);

        if final_result {
            owner.crash();
            owner = f.serve("");
        }

        finish(&mut f.client(&format!("tho cancel {id}")), "");

        if !final_result {
            owner.release();
        }

        let view = f.wait_state(
            id,
            if final_result {
                "finished"
            } else {
                "cancelled"
            },
        );
        owner.stop(&f);
        let reason = &view["synthesis"]["state"]["skipped"]["reason"];
        assert!(!f.root.path().join("synthesis.stdin").exists());

        if final_result {
            assert_eq!(reason, "cancelled");
            assert_eq!(view["result"], "rejected");
            assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
            f.calls(CALLS);
        } else {
            assert_eq!(reason, "unresolved");
            assert_eq!(view["result"], "unresolved");
            assert_eq!(view["turns"][1]["completion"]["disposition"], "cancelled");
            assert!(refuse_before_execution(&f.out).contains("saved run"));
            f.calls(&CALLS[..7]);
        }
    }
}
