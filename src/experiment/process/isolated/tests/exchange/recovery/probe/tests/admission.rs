//! Recompute the outer digest on all mixed reports. No test trusts a PID
//! to identify the observation or runs a command from the evidence.

use super::*;

#[test]
fn exactly_seven_consistent_rows_are_required_and_doubles_are_never_host_evidence() {
    let mut report = simulated(b"first");
    let screen = reopen(&report).unwrap();
    assert!(report.complete());
    assert!(screen.contains("SYNTHETIC") && !screen.contains("DEMONSTRATED"));
    assert!(screen.contains("Saved evaluator execution remains ON HOLD"));
    assert_eq!(screen, reopen(&report).unwrap());

    for stage in [
        Stage::InterruptedGuard,
        Stage::AwaitingGuardExit,
        Stage::Disposal,
        Stage::Reaping,
        Stage::Journal,
    ] {
        report.guard = GuardStatus::Stopped(stage);
        assert!(!report.complete());
        assert!(reopen(&report).unwrap().contains("Preserve the directory"));
    }

    while report.rows.pop().is_some() {
        confirm(&mut report);
        assert!(!report.complete());
        assert!(reopen(&report).unwrap().contains("HOLD · unverified"));
    }
}

#[test]
fn mixing_two_valid_runs_or_reordering_facts_breaks_the_inner_links() {
    let first = simulated(b"one run");
    let other = simulated(b"another run");
    assert!(first.complete() && other.complete());

    for index in 0..CASES.len() {
        let mut mixed = first.clone();
        mixed.rows[index] = other.rows[index].clone();
        assert!(reopen(&mixed).is_err());
    }

    let mut changed = first.clone();
    let (left, right) = changed.rows.split_at_mut(2);
    // Identical readings, different attempts. Even an intact sample entry
    // cannot be transplanted into the same position.
    std::mem::swap(&mut left[1].events[7], &mut right[0].events[7]);
    assert!(reopen(&changed).is_err());

    for change in [
        (|r: &mut Report| r.plan.version += 1) as fn(&mut Report),
        |r| r.plan.build.executable_sha256 = digest(b"other executable"),
        |r| r.plan.build.revision = "b".repeat(40),
        |r| r.plan.build.rustc = "rustc different".into(),
        |r| r.plan.observation_id = digest(b"other nonce"),
        |r| r.plan.origin = Origin::Linux,
        |r| r.plan.policy.fixture_sha256 = digest(b"other fixture"),
        |r| r.plan.policy.wall_us += 1,
        |r| r.plan.policy.memory_case_demand += 1,
        |r| r.plan.preflight.read_only = Some(true),
        |r| r.rechecked = None,
        |r| r.rechecked.as_mut().unwrap().memory = false,
        |r| r.plan.kernel.push('\n'),
        |r| r.plan.arch = "different".into(),
        |r| r.attempts[2].attempt_id = r.attempts[1].attempt_id.clone(),
        |r| r.rows[1].ticket.attempt_id = r.rows[0].ticket.attempt_id.clone(),
        |r| r.rows.swap(0, 1),
        |r| r.rows[2].events.swap(7, 9),
        |r| r.rows[2].events[3].event = Spawned(1234),
        |r| r.rows[2].events[4].sha256 = digest(b"invalid"),
    ] {
        let mut mixed = first.clone();
        change(&mut mixed);
        assert!(reopen(&mixed).is_err());
    }
}

#[test]
fn replay_checks_the_envelope_before_consuming_any_readings() {
    let report = simulated(b"reader");
    let bytes = serde_json::to_vec(&report).unwrap();
    assert!(replay(&bytes, &digest(b"different")).is_err());
    let mut changed = serde_json::to_value(&report).unwrap();
    changed["rows"][0]["passed"] = true.into();
    let bytes = serde_json::to_vec(&changed).unwrap();
    assert!(replay(&bytes, &digest(&bytes)).is_err());
    let bytes = vec![b' '; MAX_BYTES as usize + 1];
    assert!(replay(&bytes, &digest(&bytes)).is_err());
}

#[test]
fn only_the_exact_historical_refusal_replays_as_v1() {
    let screen = replay(RECORDED, TRUSTED).unwrap();
    assert!(screen.contains("cgroup v2 is read-only"));
    assert!(screen.contains("0 workload launches"));
    assert!(screen.contains("UNVERIFIED") && screen.contains("Historical v1"));
    assert!(!screen.contains("DEMONSTRATED"));
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("copy.json");
    fs::write(&file, RECORDED).unwrap();
    assert_eq!(screen, replay(&read(&file).unwrap(), TRUSTED).unwrap());
    assert_eq!(fs::read(file).unwrap(), RECORDED);
    let mut changed = RECORDED.to_vec();
    changed.push(b' ');
    assert!(replay(&changed, &digest(&changed)).is_err());
}

// Exercise the command's output and exit decision with no handle to the
// setup path. The only file the operation can create is its screen.
fn inspect_only(host: &Readings, available: bool) -> String {
    let dir = tempfile::tempdir().unwrap();
    let screen = dir.path().join("screen");
    assert_eq!(preflight(&screen, host).is_ok(), available);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    fs::read_to_string(screen).unwrap()
}

#[test]
fn injected_preflight_readings_never_require_a_setup_capability() {
    let unsupported = Readings::default();
    let mut readonly = suitable();
    readonly.read_only = Some(true);
    let mut partial = suitable();
    partial.migrate = false;
    partial.pids = false;

    for (host, reason) in [
        (unsupported, "Linux required"),
        (readonly, "cgroup v2 is read-only"),
        (partial, "pids controller"),
    ] {
        let screen = inspect_only(&host, false);
        assert!(screen.contains("BLOCKED") && screen.contains(reason));
        assert!(screen.contains("0 workload launches"));
        let mut plan = plan(b"blocked");
        plan.preflight = host;
        let mut report = Report::new(plan);
        report.guard = GuardStatus::Stopped(Stage::Preflight);
        let replay = reopen(&report).unwrap();
        assert!(replay.contains(reason) && replay.contains("0 workload launches"));
        assert!(!report.met());
    }

    for missing in [
        (|r: &mut Readings| r.user_namespace = false) as fn(&mut Readings),
        |r| r.mount_namespace = false,
        |r| r.tmpfs = false,
        |r| r.subreaper_query = false,
        |r| r.unshare = false,
        |r| r.mount = false,
        |r| r.umount = false,
        |r| r.leaf_interfaces = false,
        |r| r.memory_headroom = false,
        |r| r.read_only = None,
        |r| r.cpu = false,
        |r| r.memory = false,
        |r| r.own_leaf = false,
        |r| r.create_sibling = false,
    ] {
        let mut host = suitable();
        missing(&mut host);
        assert!(host.screen().contains("BLOCKED"));
    }

    let screen = inspect_only(&suitable(), true);
    assert!(screen.contains("appear available") && screen.contains("Only observe"));
    assert!(screen.contains("0 workload launches") && !screen.contains("DEMONSTRATED"));
}

#[test]
fn a_full_interrupted_prefix_needs_positive_guard_exit() {
    let complete = simulated(b"waiting for exit");
    assert!(complete.complete());
    let mut pending = complete.clone();

    for stage in [Stage::InterruptedGuard, Stage::AwaitingGuardExit] {
        pending.guard = GuardStatus::Stopped(stage);
        assert!(!pending.complete());
        let mut value = serde_json::to_value(&pending).unwrap();
        value.as_object_mut().unwrap().remove("guard");
        let omitted = serde_json::to_vec(&value).unwrap();
        assert!(replay(&omitted, &digest(&omitted)).is_err());
        value["guard"] = serde_json::Value::Null;
        let null = serde_json::to_vec(&value).unwrap();
        assert!(replay(&null, &digest(&null)).is_err());

        for code in [None, Some(1)] {
            let mut lost = pending.clone();
            lost.guard_exited(code);
            assert!(!lost.complete());
        }

        pending.guard_exited(Some(0));
        assert_eq!(pending.complete(), stage == Stage::AwaitingGuardExit);
    }

    let mut mixed = complete.clone();
    mixed.guard = simulated(b"another observation").guard;
    assert!(reopen(&mixed).is_err());

    // Even a correctly relinked earlier row must match the confirmed tips.
    let mut changed = complete;
    changed.rows[0].record(Event::TreeRemoved);
    assert!(reopen(&changed).is_err());
}
