//! Only the offline rehearsal requests files outside a test's own TempDir.
//! The shell and transport doubles use the real journal and portable reader.

use super::*;

#[test]
fn a_trusted_report_alone_cannot_verify_a_different_journal() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let report = capture(dir, Correct)?;
    let plan = &report.guard.plan;
    let bytes = serde_json::to_vec(&report)?;
    let trusted = digest(&bytes);
    save(dir, FINAL, &bytes)?;
    save(dir, "plan.json", &serde_json::to_vec(plan)?)?;
    let summary = report::verify_copy(dir, &trusted)?;
    assert_eq!(summary, report.summary()?);

    // A second, well-formed journal for the same plan can have a shorter
    // prefix. The portable file still replays, but the set must fail.
    let other = tempfile::tempdir()?;
    drop(claim(other.path(), plan)?);
    fs::copy(other.path().join(journal::NAME), dir.join(journal::NAME))?;
    assert_eq!(summary, replay_file(&bytes, &trusted)?);
    assert!(report::verify_copy(dir, &trusted).is_err());
    Ok(())
}

#[test]
#[ignore = "private simulated recordings for test_go_recovery.py"]
fn offline_recovery_recordings() -> Result<()> {
    let Some(destination) = std::env::var_os("ST_GO_REHEARSAL") else {
        return Ok(());
    };
    let root = Path::new(&destination);
    fs::create_dir(root)?;

    for (case, double) in [
        ("complete", Correct),
        ("wrong", WrongZero),
        ("interrupted", SaveFailed(41)),
        ("exit-unknown", Correct),
        ("stdout", Correct),
        ("stdout-hold", MissingEof),
    ] {
        let home = root.join(case);
        let lab = home.join("lab");
        let dir = lab.join("result");
        fs::create_dir_all(&dir)?;

        let mut report = if case.starts_with("stdout") {
            exercise::capture_for(&dir, Fixture::Output, double)?
        } else {
            capture(&dir, double)?
        };

        let plan = report.guard.plan.clone();
        assert_eq!(plan.mode, Mode::Simulated);

        if case == "exit-unknown" {
            let incomplete = report::Witness {
                status: Some(Exit::Code(1)),
                protocol_complete: false,
            };
            report = Report::collect(&dir, &plan, Some(incomplete))?;
        }

        let marker = format!(".st-go-spent-{}", plan.selection.observation);
        save(&home, &marker, &serde_json::to_vec(&plan)?)?;
        save(
            &lab,
            "candidate.json",
            &serde_json::to_vec(&plan.candidate)?,
        )?;
        save(
            &lab,
            "selection.json",
            &serde_json::to_vec(&plan.selection)?,
        )?;
        save(&dir, "plan.json", &serde_json::to_vec(&plan)?)?;
        save(&dir, "guard-admitted", &[])?;
        let bytes = serde_json::to_vec(&report)?;
        save(&dir, FINAL, &bytes)?;
        let summary = report.summary()?;
        let console = format!("{summary}{FINAL} · SHA-256 {}\n", digest(&bytes));
        save(&home, "simulated-console", console.as_bytes())?;
    }

    Ok(())
}
