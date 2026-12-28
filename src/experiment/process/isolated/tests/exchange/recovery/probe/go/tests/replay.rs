use super::*;

#[test]
fn verified_bytes_are_portable_and_never_start_work() {
    let root = tempfile::tempdir().unwrap();
    let guard = capture(root.path(), Correct).unwrap();
    assert!(inspect(root.path()).unwrap().starts_with("HOLD"));
    let raw = serde_json::to_vec(&guard).unwrap();
    let trusted = digest(&raw);
    let summary = guard.summary().unwrap();
    drop(root);
    let copy = tempfile::tempdir().unwrap();
    let file = copy.path().join("copy.json");
    fs::write(&file, &raw).unwrap();

    for _ in 0..2 {
        let bytes = read(&file).unwrap();
        assert!(matches!(
            replay_file(&bytes, &"0".repeat(64)),
            Err(Error::Checker(controls::Error::Untrusted))
        ));
        assert_eq!(replay_file(&bytes, &trusted).unwrap(), summary);
        assert_eq!(fs::read(&file).unwrap(), raw);
        assert_eq!(fs::read_dir(copy.path()).unwrap().count(), 1);
    }
}

fn cannot_pass(report: &Report) {
    let bytes = serde_json::to_vec(report).unwrap();
    let result = replay_file(&bytes, &digest(&bytes));
    assert!(
        result.as_ref().is_ok_and(|s| s.starts_with("HOLD")) || result.is_err(),
        "{result:?}"
    );
}

#[test]
fn copied_guard_exit_and_resigned_internal_contradictions_never_pass() {
    let original = observed(Correct);
    let changes: &[fn(&mut Guard)] = &[
        |g| g.rows.swap(1, 2),
        |g| g.rows[0].steps[1].attempt = g.rows[1].attempt.clone(),
        |g| g.rows[0].steps[1].cleanup_us = u64::MAX,
        |g| g.rows[1].input_sha256 = g.rows[2].input_sha256.clone(),
        |g| g.rows[1].receipt = g.rows[2].receipt.clone(),
        |g| g.rows[2].steps[0].staged_sha256 = digest(b"replacement"),
        |g| g.rows[2].steps[0].executed_sha256 = None,
        |g| g.rows[0].steps[1].before.usage.cpu_us = 0,
        |g| g.rows[0].steps[1].left.as_mut().unwrap().cpu_us = 30_000_000,
        |g| {
            g.rows[0].steps[1]
                .released
                .as_mut()
                .unwrap()
                .usage
                .members
                .clear()
        },
        |g| g.rows[0].steps[0].after.as_mut().unwrap().usage.memory_peak += 8,
        |g| g.rows[0].steps[0].reaped = Some(Exit::Code(1)),
        |g| g.rows[0].steps[1].before.usage.wall_us = 60_000_000,
        |g| g.rows[0].steps[1].before.logical = 0,
        |g| g.rows[0].steps[1].object_sha256 = Some(digest(b"wrong object")),
        |g| g.rows[0].steps[1].spawn_failed = true,
        |g| g.rows[0].steps[1].product.as_mut().unwrap().sha256 = digest(b"mixed"),
        |g| g.rows[1].applied.as_mut().unwrap().swap_max = 1,
        |g| g.rows[1].steps[0].before.logical = 1,
        |g| g.rows[1].steps[0].stderr.push(10),
        |g| g.rows[0].final_reading.as_mut().unwrap().usage.cpu_us += 1,
        |g| g.rows[2].final_reading.as_mut().unwrap().usage.tasks = 1,
        |g| g.rows[2].leaf_removed = false,
        |g| g.rows[2].unmounted = false,
        |g| g.rows[2].tree_removed = false,
        |g| g.rows[2].no_children = false,
        |g| g.rows[2].unexpected_children.push((45, Exit::Code(0))),
        |g| g.cleaned = false,
        |g| g.disposal = None,
        |g| g.plan.mode = Mode::ReviewedFixture,
    ];

    for change in changes {
        let mut modified = original.clone();
        change(&mut modified.guard);
        cannot_pass(&modified);
        modified.confirmation = Some(modified.binding().unwrap());
        cannot_pass(&modified);
    }

    let mut report = original.clone();
    report.exit = Some(1);
    cannot_pass(&report);
    report.exit = Some(0);
    report.confirmation = observed(WrongZero).confirmation;
    cannot_pass(&report);
    report.guard.cleaned = false;
    let summary = report.summary().unwrap();
    assert!(summary.starts_with("HOLD") && summary.contains("PASSED THE LISTED CONTROLS · 2/2"));
}
