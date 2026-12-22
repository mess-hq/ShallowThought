//! Qualify owner loss against the real local evaluator and the same double
//! used by the cache walkthrough. This is separate from hermetic CI.

use super::*;

#[test]
#[ignore = "offline Go, Python 3.11+ and an executable Codex double after a release build"]
fn cache_go_owner_loss_during_synthesis() {
    for point in [
        "synthesis-ready",
        "synthesis-intent",
        "synthesis-handoff",
        "synthesis-committed",
        "prepared",
        "rename",
    ] {
        crash_at(point);
    }
}

fn crash_at(point: &str) {
    let f = Fixture::new();
    let plan = cache_plan(&f, true);
    let wrapper = f.root.path().join("lab/tools");
    let mut expected = cache_calls(&plan);
    let launched = !matches!(point, "synthesis-ready" | "synthesis-intent");

    if launched {
        expected.push(json!({"action":"synthesis","stage":"synthesis"}));
    }

    let (mut owner, receipt) = start_cache(&f, &plan, point);
    let id = receipt["run_id"].as_str().unwrap();
    let before = f.snapshot();
    assert_eq!(before["finding"]["survivors"], json!(["oldest"]));
    assert_eq!(before["result"], "rejected");
    assert_eq!(calls(&wrapper), expected);
    owner.crash();
    fs::remove_dir_all(f.root.path().join("lab/project")).unwrap();
    fs::remove_file(wrapper.join("research-double")).unwrap();
    fs::remove_file(f.root.path().join(".tho/environment.toml")).unwrap();
    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["synthesis"], before["synthesis"]);
    assert_eq!(offline["finding"], before["finding"]);
    assert_eq!(offline["service_health"], "offline");
    let mut fresh = f.serve("");
    let blocked = matches!(point, "synthesis-intent" | "synthesis-handoff");

    if point == "synthesis-ready" {
        f.wait_state(id, "interrupted");
        finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    }

    let state = if blocked { "blocked" } else { "finished" };
    let after = f.wait_state(id, state);
    assert_eq!(after["result"], "rejected");

    for key in [
        "finding",
        "turns",
        "completed",
        "run_id",
        "plan_id",
        "deadline_unix_ms",
    ] {
        assert_eq!(after[key], before[key]);
    }

    if point != "synthesis-ready" {
        assert_eq!(after["synthesis"], before["synthesis"]);
    }

    fresh.stop(&f);
    assert_eq!(calls(&wrapper), expected);
    println!(
        "{point}: SIGKILL after 9 Go, 3 research, {} synthesis. Restart {state}, +0 calls",
        usize::from(launched)
    );

    if blocked {
        assert_eq!(after["cleanup"], "unconfirmed");
        assert!(!f.out.exists());
        return;
    }

    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
    assert_eq!(summary(&f).contains("Worker interpretation"), launched);
    check_copy(f, &wrapper, point, &after, expected);
}
