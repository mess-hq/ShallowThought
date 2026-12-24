//! The daemon, its client and the research worker have independent lifetimes.

use super::*;

pub(super) fn grants(id: &str) -> String {
    format!("tho resume --trust-local --environment operator.toml --allow-provider codex {id}")
}

#[test]
fn a_crash_after_selection_preserves_the_answer_without_requiring_a_provider() {
    let f = setup("narrow");
    let mut owner = f.serve("research-committed");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("research-committed");
    let before = f.snapshot();
    f.calls(RESEARCHED);
    assert_eq!(before["required"], "follow-up-baseline");
    assert_eq!(
        before["latest"],
        "research selected left after start, follow-up-baseline pending"
    );
    assert!(before["outstanding"].is_null());
    assert_eq!(before["finding"]["selection"]["probe"], "left");
    owner.crash();
    let root = f.root.path();
    fs::remove_dir_all(root.join("source")).unwrap();
    fs::remove_file(root.join("research-double")).unwrap();
    let snapshot = f.json(&format!("tho status {id} --json"));
    assert_eq!(snapshot["service_health"], "offline");
    assert_eq!(snapshot["research"], before["research"]);
    let mut next = f.serve("");
    finish(&mut f.client(&grants(id)), "unstarted research");
    fs::remove_file(root.join("operator.toml")).unwrap();
    f.calls(RESEARCHED);
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let after = f.wait_state(id, "finished");

    for key in ["run_id", "plan_id", "deadline_unix_ms", "research"] {
        assert_eq!(before[key], after[key]);
    }

    for key in ["selection", "proposal", "largest_groups"] {
        assert_eq!(before["finding"][key], after["finding"][key]);
    }

    assert_eq!(
        after["finding"]["observations"][0],
        before["finding"]["observations"][0]
    );
    assert_eq!(after["result"], "rejected");
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    f.calls(ALL);
    next.stop(&f);
    assert_eq!(
        fs::read_to_string(root.join("publications")).unwrap(),
        "published\n"
    );
}

#[test]
fn the_original_grant_cannot_be_spent_after_pause_or_owner_loss() {
    for point in ["dispatch", "candidate", "pause"] {
        let f = setup("narrow");
        let mut owner = f.serve(if point == "pause" { "candidate" } else { point });

        let receipt = if point == "dispatch" {
            let client = f
                .client(&format!("{} --detach --json", args(&f)))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            owner.checkpoint("dispatch");
            owner.crash();
            let accepted = status_json(client.wait_with_output().unwrap());
            owner = f.serve("");
            accepted
        } else {
            start(&f)
        };

        let id = receipt["run_id"].as_str().unwrap();

        if point == "pause" {
            owner.checkpoint("candidate");
            finish(&mut f.client(&format!("tho pause {id}")), "");
            owner.release();
            let view = f.wait_state(id, "paused");
            assert!(
                view["next_action"]
                    .as_str()
                    .unwrap()
                    .contains("--allow-provider")
            );
        } else if point == "candidate" {
            owner.checkpoint(point);
            owner.crash();
            owner = f.serve("");
        }

        let root = f.root.path();
        fs::remove_dir_all(root.join("source")).unwrap();
        let approved = grants(id);
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "unstarted research",
        );
        finish(
            &mut f.client(&approved.replace("--trust-local ", "")),
            "unstarted assignment",
        );
        fs::write(
            root.join("operator.toml"),
            OPERATOR.replace("test-model", "changed"),
        )
        .unwrap();
        finish(&mut f.client(&approved), "requires the matching");
        f.calls(if point == "dispatch" { &[] } else { FIRST });
        fs::write(root.join("operator.toml"), OPERATOR).unwrap();
        finish(&mut f.client(&approved), "");
        let view = f.wait_state(id, "finished");
        assert_eq!(view["result"], "rejected");
        assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        f.calls(ALL);
        owner.stop(&f);
    }
}

#[test]
fn uncertainty_before_spawn_or_after_worker_exit_blocks_the_slot_and_all_redispatch() {
    for point in ["research-intent", "research-handoff"] {
        let f = setup("narrow");
        let mut owner = f.serve(point);
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint(point);
        owner.crash();
        let view = f.json(&format!("tho status {id} --json"));
        assert_eq!(view["state"], "blocked");
        assert_eq!(view["cleanup"], "unconfirmed");
        assert_eq!(view["outstanding"]["step"], "research");
        assert_eq!(view["outstanding"]["id"], view["research"]["id"]);
        assert!(view["research"]["completion"].is_null());
        assert_eq!(view["finding"]["correctness"], "rejected");
        let mut next = f.serve("");

        for cmd in [
            grants(id),
            format!("tho resume --trust-local {id}"),
            format!(
                "tho retry --trust-local {id} {}",
                view["attempt_id"].as_str().unwrap()
            ),
        ] {
            finish(&mut f.client(&cmd), "cleanup unconfirmed");
        }

        finish(&mut f.client(&format!("tho cancel {id}")), "");
        let another = args(&f).replace("--out result", "--out another --detach");
        finish(&mut f.client(&another), "slot held");
        f.calls(if point == "research-intent" {
            FIRST
        } else {
            RESEARCHED
        });
        assert_eq!(view["research"], f.snapshot()["research"]);
        assert!(!f.out.exists());
        next.stop(&f);
    }
}

#[test]
fn cancelling_or_expiring_before_the_worker_preserves_the_rejection() {
    for cancel in [false, true] {
        let f = setup("narrow");
        let mut owner = f.serve("candidate");
        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("candidate");
        let before = f.snapshot();
        assert_eq!(before["required"], "research");
        assert_eq!(before["finding"]["correctness"], "rejected");

        let (state, reason) = if cancel {
            finish(&mut f.client(&format!("tho cancel {id}")), "");
            owner.release();
            ("cancelled", "cancelled")
        } else {
            owner.crash();
            f.expire();
            owner = f.serve("");
            ("expired", "deadline_expired")
        };

        let view = f.wait_state(id, state);
        assert_eq!(view["result"], "unresolved");
        assert_eq!(view["finding"]["correctness"], "rejected");
        assert_eq!(view["finding"]["stop_reason"], reason);
        assert!(view["research"].is_null());
        verify(&f.out, true).unwrap();
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(FIRST);
        owner.stop(&f);
    }
}

#[test]
fn a_pause_during_the_turn_commits_once_and_waits_for_local_trust() {
    let f = setup("narrow");
    let mut owner = f.serve("research-handoff");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("research-handoff");
    finish(&mut f.client(&format!("tho pause {id}")), "");
    owner.release();
    let view = f.wait_state(id, "paused");
    assert_eq!(view["finding"]["selection"]["probe"], "left");
    assert_eq!(view["cleanup"], "confirmed");
    f.calls(RESEARCHED);
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let after = f.wait_state(id, "finished");
    assert_eq!(after["research"], view["research"]);
    f.calls(ALL);
    owner.stop(&f);
}

#[test]
fn cancellation_of_an_active_or_late_worker_never_installs_its_answer() {
    for point in ["active", "research-handoff", "research-committed"] {
        let f = setup("narrow");
        let mut owner = f.serve(point);

        if point == "active" {
            File::create(f.root.path().join("block")).unwrap();
        }

        let receipt = start(&f);
        let id = receipt["run_id"].as_str().unwrap();

        if point == "active" {
            wait_for_input(&f);
        } else {
            owner.checkpoint(point);
        }

        finish(&mut f.client(&format!("tho cancel {id}")), "");

        if point != "active" {
            owner.release();
        }

        let view = f.wait_state(id, "cancelled");
        assert_eq!(view["result"], "unresolved");
        assert_eq!(view["cleanup"], "confirmed");
        assert_eq!(view["finding"]["stop_reason"], "cancelled");
        assert_eq!(view["finding"]["correctness"], "rejected");
        // Cancellation after the commit preserves the historical choice.
        assert_eq!(
            view["finding"]["selection"].is_object(),
            point == "research-committed"
        );
        verify(&f.out, true).unwrap();
        assert!(refuse_before_execution(&f.out).contains("saved run"));
        f.calls(RESEARCHED);
        owner.stop(&f);
    }
}

fn wait_for_input(f: &Fixture) {
    let until = Instant::now() + Duration::from_secs(10);

    while !f.root.path().join("input").exists() {
        assert!(Instant::now() < until, "no worker input, {}", f.snapshot());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_original_deadline_stops_and_reaps_a_blocked_worker() {
    let f = setup("narrow");
    let root = f.root.path();
    File::create(root.join("block")).unwrap();
    let campaign = RESEARCH.replace("version = 1", "version = 1\nbudget_seconds = 3");
    fs::write(root.join("source/choose.toml"), campaign).unwrap();
    let mut owner = f.serve("");
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    wait_for_input(&f);
    let view = f.wait_state(id, "expired");
    let turn = &view["research"];
    assert_eq!(turn["completion"]["disposition"], "expired");
    assert_eq!(turn["completion"]["status"], "timeout");
    assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(view["result"], "unresolved");
    assert_eq!(view["cleanup"], "confirmed");
    assert_eq!(view["finding"]["stop_reason"], "deadline_expired");
    assert_eq!(view["finding"]["correctness"], "rejected");
    assert!(view["finding"]["selection"].is_null());
    assert!(view["outstanding"].is_null());
    verify(&f.out, true).unwrap();
    assert!(refuse_before_execution(&f.out).contains("saved run"));
    f.calls(RESEARCHED);
    owner.stop(&f);
}

#[test]
fn a_missing_workspace_leaves_the_turn_unspent_until_both_grants_are_renewed() {
    let f = setup("narrow");
    let scratch = f.root.path().join("scratch");
    let mut owner = f.configured("", &[("TMPDIR", scratch.to_str().unwrap())]);
    let receipt = start(&f);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "interrupted");
    assert!(view["research"].is_null() && view["outstanding"].is_null());
    assert_eq!(view["required"], "research");
    assert_eq!(view["finding"]["correctness"], "rejected");
    assert!(
        view["latest"]
            .as_str()
            .unwrap()
            .contains("research workspace unavailable")
    );
    f.calls(FIRST);
    fs::create_dir(&scratch).unwrap();
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "unstarted research",
    );
    f.calls(FIRST);
    finish(&mut f.client(&grants(id)), "");
    let after = f.wait_state(id, "finished");
    assert_eq!(after["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    f.calls(ALL);
    owner.stop(&f);
}

#[test]
fn the_deadline_closes_a_run_whose_workspace_never_became_available() {
    let f = setup("narrow");
    let root = f.root.path();
    let campaign = RESEARCH.replace("version = 1", "version = 1\nbudget_seconds = 3");
    fs::write(root.join("source/choose.toml"), campaign).unwrap();
    let scratch = root.join("scratch");
    let mut owner = f.configured("", &[("TMPDIR", scratch.to_str().unwrap())]);
    start(&f);
    let until = Instant::now() + Duration::from_secs(10);

    // Watch the published file. Status would report expiry by itself.
    while !f.out.exists() {
        assert!(Instant::now() < until, "{}", f.snapshot());
        std::thread::sleep(Duration::from_millis(20));
    }

    let record = f.record();
    assert_eq!(record["verdict"], "unresolved");
    assert_eq!(record["investigation"]["closed"], "timeout");
    assert_eq!(
        record["investigation"]["finding"]["correctness"],
        "rejected"
    );
    assert!(record["investigation"]["research"].is_null());
    verify(&f.out, true).unwrap();
    f.calls(FIRST);
    owner.stop(&f);
}
