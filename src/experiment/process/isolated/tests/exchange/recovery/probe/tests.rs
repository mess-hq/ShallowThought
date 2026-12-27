//! Construct counter readings only in memory. No pressure fixture, mount,
//! signal or cgroup access on the replay path, including on non-Linux hosts.

use super::*;

fn simulated() -> Report {
    Report {
        policy: Policy::reviewed(),
        kernel: "synthetic".into(),
        arch: "test".into(),
        cgroup_v2: true,
        read_only: Some(false),
        stopped_at: None,
        rows: CASES.map(|(side, load)| row(side, load)).to_vec(),
    }
}

fn row(side: Side, load: Load) -> Row {
    let group = 41;
    let before = Sample {
        wall_us: 50_000,
        cpu_us: 10_000,
        memory_peak: 10 << 20,
        scratch_used: SCRATCH / 2,
        populated: 1,
        members: vec![group],
    };
    let after = Sample {
        wall_us: 80_000,
        cpu_us: 20_000,
        memory_peak: 20 << 20,
        scratch_used: SCRATCH,
        ..before.clone()
    };

    let (wall_us, cpu_us) = match load {
        Load::Busy => (500_000, STOP_CPU),
        Load::Idle => (STOP_WALL, 25_000),
    };

    let trigger = Sample {
        wall_us,
        cpu_us,
        ..after.clone()
    };
    let end = Sample {
        wall_us: wall_us + 10_000,
        cpu_us: cpu_us + 1_000,
        populated: 0,
        members: vec![],
        ..trigger.clone()
    };
    let applied = Applied {
        memory_max: MEMORY,
        swap_max: 0,
        pids_max: 4,
        cpu_max: "50000 100000".into(),
        tmpfs_bytes: SCRATCH,
    };
    let data = Observations {
        applied: Some(applied),
        witnessed_group: Some(group),
        before: Some(before),
        owner_signal: Some(9),
        after: Some(after),
        trigger: Some(trigger),
        kill_sent: true,
        reaped: vec![(group, Some(9))],
        no_children: true,
        end: Some(end),
        journal_groups: Some((side == Side::After).then_some(group).into_iter().collect()),
        held_without_receipt: true,
        group_removed: true,
        tree_removed: true,
    };
    Row { side, load, data }
}

fn reopen(report: &Report) -> io::Result<String> {
    let bytes = serde_json::to_vec(report).unwrap();
    replay(&bytes, &digest(&bytes))
}

#[test]
fn only_both_sides_and_both_stops_can_meet_the_bounded_question() {
    let mut report = simulated();
    let screen = reopen(&report).unwrap();
    assert!(screen.contains("OBSERVED within bounds on this host only"));
    assert!(screen.contains("Saved evaluator execution remains ON HOLD"));
    assert_eq!(screen, reopen(&report).unwrap());

    for count in (0..4).rev() {
        report.rows.truncate(count);
        assert!(reopen(&report).unwrap().contains("UNVERIFIED"));
    }
}

#[test]
fn replay_checks_bytes_identity_order_and_shape_before_interpreting_counters() {
    let mut report = simulated();
    let bytes = serde_json::to_vec(&report).unwrap();
    assert!(replay(&bytes, &digest(b"different")).is_err());
    let mut changed = serde_json::to_value(&report).unwrap();
    changed["rows"][0]["data"]["passed"] = true.into();
    let bytes = serde_json::to_vec(&changed).unwrap();
    assert!(replay(&bytes, &digest(&bytes)).is_err());
    let bytes = vec![b' '; MAX_BYTES as usize + 1];
    assert!(replay(&bytes, &digest(&bytes)).is_err());

    for change in [
        (|r: &mut Report| r.policy.version += 1) as fn(&mut Report),
        |r| r.policy.fixture_sha256 = digest(b"other"),
        |r| r.policy.wall_us += 1,
        |r| r.rows.swap(0, 1),
        |r| r.rows[1] = r.rows[0].clone(),
        |r| r.read_only = Some(true),
        |r| r.kernel.push('\n'),
    ] {
        let mut changed = report.clone();
        change(&mut changed);
        assert!(reopen(&changed).is_err());
    }

    report.stopped_at = Some(Stage::Disposal);
    assert!(reopen(&report).unwrap().contains("UNVERIFIED"));
}

fn unverified(changes: &[fn(&mut Observations)]) {
    for (index, change) in changes.iter().enumerate() {
        let mut report = simulated();
        change(&mut report.rows[1].data);
        let screen = reopen(&report).unwrap();
        assert!(screen.contains("UNVERIFIED"), "mutation {index}: {screen}");
    }
}

#[test]
fn a_checkpoint_does_not_establish_identity_survival_or_cleanup() {
    unverified(&[
        |d| d.witnessed_group = None,
        |d| d.journal_groups = Some(vec![]),
        |d| d.journal_groups = Some(vec![42]),
        |d| d.held_without_receipt = false,
        |d| d.owner_signal = Some(15),
        |d| d.before.as_mut().unwrap().members.push(42),
        |d| d.after.as_mut().unwrap().populated = 0,
        |d| d.trigger.as_mut().unwrap().members.clear(),
        |d| d.kill_sent = false,
        |d| d.reaped[0].1 = None,
        |d| d.no_children = false,
        |d| d.end.as_mut().unwrap().populated = 1,
        |d| d.end.as_mut().unwrap().members.push(41),
        |d| d.group_removed = false,
        |d| d.tree_removed = false,
    ]);
    let mut report = simulated();
    report.rows[0].data.journal_groups = Some(vec![41]);
    assert!(reopen(&report).unwrap().contains("UNVERIFIED"));
}

#[test]
fn a_rate_limit_and_an_early_stop_do_not_prove_the_final_totals() {
    unverified(&[
        |d| d.applied = None,
        |d| d.applied.as_mut().unwrap().swap_max = 1,
        |d| d.applied.as_mut().unwrap().memory_max += 1,
        |d| d.applied.as_mut().unwrap().tmpfs_bytes += 1,
        |d| d.applied.as_mut().unwrap().cpu_max = "max 100000".into(),
        |d| d.applied.as_mut().unwrap().pids_max += 1,
        |d| d.before = None,
        |d| d.after = None,
        |d| d.trigger = None,
        |d| d.end = None,
        |d| d.after.as_mut().unwrap().scratch_used = SCRATCH / 2,
        |d| d.trigger.as_mut().unwrap().wall_us = 1,
        |d| d.trigger.as_mut().unwrap().cpu_us = STOP_CPU - 1,
        |d| d.end.as_mut().unwrap().cpu_us = CPU_US + 1,
        |d| d.end.as_mut().unwrap().cpu_us = 1,
        |d| d.end.as_mut().unwrap().wall_us = WALL_US + 1,
        |d| d.end.as_mut().unwrap().memory_peak = MEMORY + 1,
        |d| d.trigger.as_mut().unwrap().scratch_used = SCRATCH + 1,
    ]);
    let mut report = simulated();
    report.rows[2].data.trigger.as_mut().unwrap().wall_us -= 1;
    assert!(reopen(&report).unwrap().contains("UNVERIFIED"));
}

#[test]
fn a_read_only_host_records_no_start_and_cannot_substitute_a_double() {
    let screen = replay(RECORDED, TRUSTED).unwrap();
    assert!(screen.contains("cgroup v2 is read-only"));
    assert!(screen.contains("0 workload launches"));
    assert!(screen.contains("UNVERIFIED"));
    assert!(!screen.contains("OBSERVED"));
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("copy.json");
    fs::write(&file, RECORDED).unwrap();
    assert_eq!(screen, replay(&read(&file).unwrap(), TRUSTED).unwrap());
}
