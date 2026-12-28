use super::*;

#[test]
fn verified_bytes_are_portable_and_never_start_work() {
    for (double, counts, charge) in [
        (
            SaveFailed(41),
            "1 confirmed spawn · 0 confirmed releases · compiler release unknown · 0/4 confirmed exec · 0/3 receipts",
            "build",
        ),
        (
            SaveFailed(42),
            "2 confirmed spawns · 1 confirmed release · linker release unknown · 1/4 confirmed exec · 0/3 receipts",
            "build",
        ),
        (
            SaveFailed(43),
            "3 confirmed spawns · 2 confirmed releases · n-is-0 release unknown · 2/4 confirmed exec · 1/3 receipts",
            ZERO,
        ),
        (
            SaveFailed(44),
            "4 confirmed spawns · 3 confirmed releases · n-is-1 release unknown · 3/4 confirmed exec · 2/3 receipts",
            ONE,
        ),
        (
            Correct,
            "4 confirmed spawns · 4 confirmed releases · 4/4 confirmed exec · 3/3 receipts",
            "",
        ),
    ] {
        portable(double, counts, charge);
    }
}

fn portable(double: Double, counts: &str, charge: &str) {
    let root = tempfile::tempdir().unwrap();
    let guard = capture(root.path(), double).unwrap();
    let inspected = inspect(root.path()).unwrap();
    assert!(inspected.starts_with("HOLD"));
    assert!(inspected.contains(counts), "{inspected}");
    let raw = serde_json::to_vec(&guard).unwrap();
    let trusted = digest(&raw);
    let summary = guard.summary().unwrap();
    assert!(summary.contains(counts));

    if double == Correct {
        assert!(summary.starts_with("SIMULATED"));
        assert!(!summary.contains("unknown") && !summary.contains("charge possible"));
    } else {
        assert_eq!(summary, inspected);
        assert!(
            summary
                .lines()
                .any(|line| line.starts_with(charge) && line.ends_with("charge possible"))
        );
    }

    drop(root);
    let copy = tempfile::tempdir().unwrap();
    let file = copy.path().join("copy.json");
    fs::write(&file, &raw).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();

    for _ in 0..2 {
        let bytes = read(&file).unwrap();
        assert!(matches!(
            replay_file(&bytes, &"0".repeat(64)),
            Err(Error::Checker(controls::Error::Untrusted))
        ));
        assert_eq!(replay_file(&bytes, &trusted).unwrap(), summary);
        let cold = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "experiment::process::isolated::tests::exchange::recovery::probe::go::on_request",
                "--ignored",
                "--nocapture",
            ])
            .current_dir(copy.path())
            .env_clear()
            .env("ST_GO_ACTION", "replay")
            .env("ST_GO_PATH", &file)
            .env("ST_GO_DIGEST", &trusted)
            .output()
            .unwrap();
        assert!(cold.status.success(), "{cold:?}");
        assert!(String::from_utf8(cold.stdout).unwrap().contains(&summary));
        assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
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
        |g| g.rows[1].steps[0].stdout_discarded = 1,
        |g| g.rows[0].steps[1].stderr_discarded = 1,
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
    report.witness.as_mut().unwrap().status = Some(Exit::Code(1));
    cannot_pass(&report);
    report.witness.as_mut().unwrap().protocol_complete = false;
    report.witness.as_mut().unwrap().status = Some(Exit::Code(0));
    report.confirmation = Some(report.binding().unwrap());
    cannot_pass(&report);
    report.witness = Some(report::Witness::SUCCESS);
    report.confirmation = observed(WrongZero).confirmation;
    cannot_pass(&report);
    report.guard.cleaned = false;
    let summary = report.summary().unwrap();
    assert!(summary.starts_with("HOLD") && summary.contains("PASSED THE LISTED CONTROLS · 2/2"));
}

fn rebind_link(report: &mut Report, edit: impl FnOnce(&mut Step, &mut Step)) {
    let row = &mut report.guard.rows[0];
    let budget = Budget::new(&report.guard.plan.candidate.policy, 0, row.since_us);
    let [compiler, linker] = &mut row.steps[..] else {
        panic!("two tools");
    };
    edit(compiler, linker);
    linker.left = Some(budget.balance(linker.released.as_ref().unwrap()));
    report.confirmation = Some(report.binding().unwrap());
}

#[test]
fn retained_allocations_must_fit_the_handoff_even_with_a_new_balance() {
    let original = observed(Correct);
    assert!(original.summary().unwrap().starts_with("SIMULATED"));
    let before = original.guard.rows[0].steps[0].before.usage.scratch_used;
    let last = original.guard.rows[0]
        .final_reading
        .as_ref()
        .unwrap()
        .usage
        .scratch_used;

    for bad in [1, before, last, last + 4096] {
        let mut changed = original.clone();
        rebind_link(&mut changed, |compiler, linker| {
            compiler.after.as_mut().unwrap().usage.scratch_used = bad;
            linker.before.usage.scratch_used = bad;
            linker.released.as_mut().unwrap().usage.scratch_used = bad;
        });
        cannot_pass(&changed);
    }

    // Preserve the total logical bytes and the linker's computed balance.
    // Neither output can be shorter than the header checked at capture.
    let total = (exercise::OBJECT.len() + exercise::LINKED.len()) as u64;
    for bytes in [68, total - 64] {
        let mut changed = original.clone();
        rebind_link(&mut changed, |compiler, linker| {
            compiler.product.as_mut().unwrap().bytes = bytes;
            linker.product.as_mut().unwrap().bytes = total - bytes;
            let logical = compiler.before.logical + bytes;
            compiler.after.as_mut().unwrap().logical = logical;
            linker.before.logical = logical;
            linker.released.as_mut().unwrap().logical = logical;
        });
        cannot_pass(&changed);
    }
}

#[test]
fn late_cpu_at_the_handoff_is_charged_once_to_the_second_launch() {
    let mut report = observed(Correct);
    rebind_link(&mut report, |_, linker| {
        linker.before.usage.cpu_us += 1000;
        linker.released.as_mut().unwrap().usage.cpu_us += 1000;
    });
    let summary = report.summary().unwrap();
    assert!(summary.starts_with("SIMULATED"));
    let receipt = report.guard.rows[0].receipt.as_ref().unwrap();
    let notes = &receipt.diagnostics;
    assert_eq!(notes.launches[1].cpu_ms, Some(20));
    let line = summary.lines().find(|l| l.contains("link ·")).unwrap();
    assert!(
        line.contains("20011 µs step") && line.contains("1000 µs handoff"),
        "{line}"
    );
    assert!(line.contains("91002 µs cumulative"));
}

#[test]
fn a_lost_acknowledgment_does_not_erase_a_committed_receipt_or_bundle() {
    for at_bundle in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let plan = exercise::plan(b"lost acknowledgment");
        let (mut writer, id) = claim(dir, &plan).unwrap();
        let mut received = 0;

        let mut checkpoint = |fact| {
            if matches!(fact, Fact::Received(_)) {
                received += 1;
            }

            let lose = if at_bundle {
                matches!(fact, Fact::Bundle(_))
            } else {
                received == 3 && matches!(fact, Fact::Received(_))
            };

            writer.checkpoint(id, fact)?;

            if lose {
                return Err(Error::Lost);
            }

            Ok(())
        };

        let mut save_prefix = |guard: &Guard| save(dir, PROGRESS, &serde_json::to_vec(guard)?);
        let mut host = Host::new(dir, plan.clone(), &mut checkpoint, &mut save_prefix).unwrap();
        let result = host.run(|trial, input, _| exercise::attempt(trial, input, Correct));
        assert!(matches!(result, Err(Error::Lost)));
        drop(host);
        drop(writer);
        let snapshot = Snapshot::inspect(dir).unwrap();
        let check = snapshot.current().unwrap();
        assert_eq!(check.records.len(), 3);
        assert_eq!(check.bundle.is_some(), at_bundle);
        assert_eq!(check.groups, [vec![41, 42], vec![43], vec![44]]);
        assert!(check.held() && check.cleanup.is_none());
        let report = Report::collect(dir, &plan, None).unwrap();
        assert!(report.guard.bundle.is_none());
        assert_eq!(
            report.guard.rows.last().unwrap().receipt.is_some(),
            at_bundle
        );
        let summary = inspect(dir).unwrap();
        assert_eq!(summary, inspect(dir).unwrap());
        assert!(summary.starts_with("HOLD") && summary.contains("3/3 receipts"));
        assert_eq!(
            summary.contains("PASSED THE LISTED CONTROLS · 2/2"),
            at_bundle
        );
        assert!(summary.contains("Cleanup unconfirmed"));
        let copy = serde_json::to_vec(&report).unwrap();
        let recorded = serde_json::to_value(&report).unwrap();
        assert_eq!(
            recorded["cold"][0]["receipts"][2]["raw"],
            check.records[2].raw
        );
        drop(root);
        assert_eq!(summary, replay_file(&copy, &digest(&copy)).unwrap());
    }
}

#[test]
fn damaged_journal_suffix_preserves_only_the_verified_prefix() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    capture(dir, LostBeforeLink).unwrap();
    let db = rusqlite::Connection::open(dir.join(journal::NAME)).unwrap();
    db.execute(
        "DELETE FROM facts WHERE number=(SELECT MAX(number) FROM facts)",
        [],
    )
    .unwrap();
    drop(db);
    let raw = fs::read(dir.join(journal::NAME)).unwrap();
    let summary = inspect(dir).unwrap();
    assert_eq!(summary, inspect(dir).unwrap());
    assert!(summary.starts_with("HOLD") && summary.contains("charge possible"));
    assert_eq!(summary.matches("unknown · damaged journal").count(), 2);
    assert!(!summary.contains("unstarted"));
    assert_eq!(fs::read(dir.join(journal::NAME)).unwrap(), raw);
}

#[test]
fn observer_keeps_exit_and_stage_when_the_protocol_breaks() {
    for dispatched in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let plan = exercise::plan(b"interrupted setup");
        let (mut writer, owner) = claim(dir, &plan).unwrap();
        let mut guard = Guard::new(plan.clone()).unwrap();

        if dispatched {
            let attempt = Evidence::from_frozen(&guard.manifest)
                .unwrap()
                .attempts()
                .next()
                .unwrap()
                .to_owned();
            writer
                .checkpoint(owner, Fact::Dispatch(attempt.clone()))
                .unwrap();
            guard.rows.push(Row {
                attempt,
                ..Row::default()
            });
        }

        save(dir, PROGRESS, &serde_json::to_vec(&guard).unwrap()).unwrap();
        drop(writer);

        let status = if dispatched {
            Exit::Signal(9)
        } else {
            Exit::Code(1)
        };

        let witness = report::Witness {
            status: Some(status),
            protocol_complete: false,
        };
        let report = Report::collect(dir, &plan, Some(witness)).unwrap();
        let summary = report.summary().unwrap();
        assert!(summary.starts_with("HOLD") && summary.contains("0/4 confirmed exec"));
        assert!(report.confirmation.is_none() && summary.contains("protocol incomplete"));

        if dispatched {
            assert!(summary.contains("signal 9") && summary.contains("boundary setup"));
            assert!(summary.contains("charge possible"));
        } else {
            assert!(summary.contains("exit 1") && summary.contains("guard admission"));
        }

        let bytes = serde_json::to_vec(&report).unwrap();
        assert_eq!(summary, replay_file(&bytes, &digest(&bytes)).unwrap());
        assert_eq!(
            Snapshot::inspect(dir)
                .unwrap()
                .current()
                .unwrap()
                .groups
                .len(),
            usize::from(dispatched)
        );
    }
}
