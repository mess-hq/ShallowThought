use super::*;

#[test]
fn the_original_trial_keeps_its_pins_and_serialized_report() {
    let original = observed(Correct);
    let policy = &original.guard.plan.candidate.policy;
    assert_eq!(policy.fixture(), Fixture::Trial);
    assert_eq!(policy.run.stdout_bytes.get(), 256);
    assert_eq!(policy.run.stderr_bytes.get(), 256);
    // Produced by the unmodified offline double on the PR #112 merge.
    assert_eq!(
        hash(&original).unwrap(),
        "7c24880fbb760d6dae47b1b5c2a01fde7cfa18347cf18ea93028a06d30bd267e"
    );
    let changed = Fixture::Output.policy();
    assert_ne!(policy.fixture_sha256, changed.fixture_sha256);
    assert_ne!(policy.runner, changed.runner);
    assert_eq!(changed.build, policy.build);
    assert_eq!(changed.run.stdout_bytes.get(), 4096);
    assert_eq!(changed.run.stderr_bytes.get(), 256);
    assert_eq!(changed.run.scratch_bytes.get(), 4096);
    assert_eq!(
        changed.inputs,
        Some([r#"{"n": 1}"#.into(), r#"{"n":2}"#.into()])
    );
}

#[test]
fn even_consistently_rehashed_mixed_selections_never_reach_dispatch() -> Result<()> {
    let plan = exercise::selected(b"output", Fixture::Output);
    let changes: &[fn(&mut Policy)] = &[
        |p| p.fixture_sha256 = SOURCE_SHA.into(),
        |p| p.runner = Policy::fixed().runner,
        |p| p.run = Policy::fixed().run,
        |p| p.run.stdout_bytes = 4097.try_into().unwrap(),
        |p| p.run.stderr_bytes = p.run.stdout_bytes,
        |p| p.inputs.as_mut().unwrap().swap(0, 1),
        |p| p.inputs.as_mut().unwrap()[0] = r#"{"n":1}"#.into(),
        |p| p.inputs = None,
        |p| p.build.stdout_bytes = 8192.try_into().unwrap(),
        |p| p.outer_us += 1,
    ];

    for change in changes {
        let mut mixed = plan.clone();
        change(&mut mixed.candidate.policy);
        mixed.selection.policy_sha256 = hash(&mixed.candidate.policy)?;
        mixed.selection.candidate_sha256 = hash(&mixed.candidate)?;
        mixed.approved_sha256 = hash(&mixed.selection)?;
        let slot = tempfile::tempdir()?;
        assert!(claim(slot.path(), &mixed).is_err());
        assert_eq!(fs::read_dir(slot.path())?.count(), 0);
    }

    let dir = tempfile::tempdir()?;
    let mut checkpoint = |_| panic!("unexpected dispatch");
    let mut save = |_: &Guard| Ok(());
    let mut host = Host::new(dir.path(), plan.clone(), &mut checkpoint, &mut save)?;
    let other = exercise::selected(b"other", Fixture::Output);
    let historical = exercise::plan(b"output");

    for manifest in [other.manifest()?, historical.manifest()?] {
        host.guard.manifest = manifest;
        assert!(host.run(|_, _, _| panic!("unexpected workload")).is_err());
    }

    Ok(())
}

#[test]
fn a_different_receipt_cannot_permit_the_next_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let plan = exercise::selected(b"receipt", Fixture::Output);
    let (mut writer, owner) = claim(dir.path(), &plan)?;
    let mut receipts = 0;

    let mut checkpoint = |mut fact| {
        if let Fact::Received(receipt) = &mut fact {
            receipts += 1;

            if receipts == 2 {
                receipt.sha256 = digest(b"other receipt");
            }
        }

        writer.checkpoint(owner, fact)
    };

    let mut save_progress = |guard: &Guard| save(dir.path(), PROGRESS, &serde_json::to_vec(guard)?);
    let mut host = Host::new(dir.path(), plan, &mut checkpoint, &mut save_progress)?;
    assert!(
        host.run(|h, input, _| exercise::attempt(h, input, Correct))
            .is_err()
    );
    assert_eq!(host.guard.rows.len(), 2);
    drop(host);
    drop(writer);
    let saved = Snapshot::inspect(dir.path())?;
    let check = saved.current().unwrap();
    assert_eq!(check.groups, [vec![41, 42], vec![43]]);
    assert_eq!(check.records.len(), 1);
    assert!(check.held() && check.unresolved().is_some());
    Ok(())
}

#[test]
fn no_rehash_can_turn_a_different_failure_into_the_output_experiment() -> Result<()> {
    let original = output(Correct);
    let changes: &[fn(&mut Guard)] = &[
        |g| g.plan.candidate.policy.run.stdout_bytes = 4097.try_into().unwrap(),
        |g| g.plan.candidate.policy.inputs.as_mut().unwrap().swap(0, 1),
        |g| g.plan.candidate.toolchain.push('x'),
        |g| g.plan.selection.executable_sha256 = digest(b"other"),
        |g| g.rows[1].input_sha256 = g.rows[2].input_sha256.clone(),
        |g| g.rows[1].steps[0].capture = None,
        |g| g.rows[1].receipt = None,
        |g| g.rows[2].attempt = g.rows[1].attempt.clone(),
        |g| g.rows[2].receipt = g.rows[1].receipt.clone(),
        |g| g.rows[2].steps[0].capture = None,
        |g| g.rows[2].steps[0].capture = Some(Capture::BeforeReap),
        |g| g.rows[2].steps[0].truncated = false,
        |g| g.rows[2].steps[0].stdout_discarded = 0,
        |g| g.rows[2].steps[0].stdout_discarded = 2,
        |g| g.rows[2].steps[0].stderr_discarded = 1,
        |g| g.rows[2].steps[0].reaped = Some(Exit::Signal(9)),
        |g| g.rows[2].steps[0].reaped = Some(Exit::Code(1)),
        |g| g.rows[2].steps[0].reaped = None,
        |g| g.rows[2].steps[0].product.as_mut().unwrap().sha256 = digest(b"other input"),
        |g| g.rows[2].steps[0].staged_sha256 = digest(b"other image"),
        |g| g.rows[2].stop = Some(Stop::Wall),
        |g| g.rows[2].stop = None,
        |g| g.rows[2].kill_sent = Some(true),
        |g| g.rows[2].final_reading.as_mut().unwrap().usage.cpu_us = 500_000,
        |g| g.rows[2].final_reading = None,
        |g| g.rows[2].leaf_removed = false,
        |g| g.rows[2].no_children = false,
        |g| g.disposal = Some(Disposal::Failed),
        |g| g.cleaned = false,
    ];

    for (index, change) in changes.iter().enumerate() {
        let mut modified = original.clone();
        change(&mut modified.guard);
        modified.confirmation = Some(modified.binding()?);
        let bytes = serde_json::to_vec(&modified)?;
        let read = replay_file(&bytes, &digest(&bytes));
        assert!(
            read.is_err() || read.unwrap().starts_with("HOLD"),
            "change {index}"
        );
    }

    let bytes = serde_json::to_vec(&original)?;
    assert!(matches!(
        replay_file(&bytes, &digest(b"independent wrong pin")),
        Err(Error::Checker(controls::Error::Untrusted))
    ));
    Ok(())
}

#[test]
fn a_held_stream_preserves_the_first_result_and_the_possible_charge() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let report = capture_for(dir, Fixture::Output, MissingEof)?;
    let plan = &report.guard.plan;
    let bytes = serde_json::to_vec(&report)?;
    let trusted = digest(&bytes);
    let summary = report.summary()?;
    assert!(summary.starts_with("HOLD"));
    assert!(summary.contains("n-is-1 · 4,096 B stdout retained · 0 B excess · matched"));
    assert!(summary.contains("n-is-2 · 1 Started · no receipt · charge possible"));
    assert!(!report.guard.cleaned && report.guard.disposal.is_none());
    let journal = fs::read(dir.join(journal::NAME))?;

    for _ in 0..2 {
        let snapshot = Snapshot::inspect(dir)?;
        let check = snapshot.current().unwrap();
        assert_eq!(check.groups, [vec![41, 42], vec![43], vec![44]]);
        assert_eq!(check.records.len(), 2);
        assert_eq!(check.unresolved(), Some(check.ids[2].as_str()));
        assert!(check.held() && check.bundle.is_none());
        assert_eq!(inspect(dir)?, summary);
        assert!(matches!(
            Writer::open(dir)?.claim(plan.manifest()?, vec![], 1),
            Err(Error::Held)
        ));
        assert_eq!(fs::read(dir.join(journal::NAME))?, journal);
    }

    let copy = tempfile::tempdir()?;
    save(copy.path(), FINAL, &bytes)?;
    save(copy.path(), "plan.json", &serde_json::to_vec(plan)?)?;
    fs::copy(dir.join(PROGRESS), copy.path().join(PROGRESS))?;
    root.close()?;
    assert!(report::verify_copy(copy.path(), &trusted).is_err());
    save(copy.path(), journal::NAME, &journal)?;
    assert_eq!(report::verify_copy(copy.path(), &trusted)?, summary);
    assert_eq!(
        replay_file(&read(&copy.path().join(FINAL))?, &trusted)?,
        summary
    );
    Ok(())
}
