use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::super::{
    Cap, Error, Result,
    controls::Kit,
    digest, measure,
    record::{self, verify},
};

#[test]
fn replay_a_read_only_copy_without_a_decision_or_control_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let original = root.path().join("source");
    let copy = root.path().join("copy");
    let (record, expected) = Kit::load()?.run("A", "t05", "t04")?;
    let trusted = record::save(&original, &record, &expected)?;
    fs::create_dir(&copy)?;
    fs::copy(original.join("record.json"), copy.join("record.json"))?;
    fs::remove_dir_all(original)?;
    fs::set_permissions(copy.join("record.json"), fs::Permissions::from_mode(0o400))?;
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o500))?;
    let checked = verify(&copy, &trusted);
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o700))?;
    assert_eq!(checked?, (record, expected));
    assert_eq!(fs::read_dir(copy)?.count(), 1);
    Ok(())
}

#[test]
fn a_changed_microsecond_or_missing_pair_breaks_integrity_before_evaluation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("run");
    let (mut raw, finding) = Kit::load()?.run("A", "t05", "t04")?;
    let trusted = record::save(&dir, &raw, &finding)?;
    let file = dir.join("record.json");
    let row = &mut raw.steps[0].block.rows[2];
    let original = row.clone();
    let mut fields: Vec<_> = row.split(',').map(String::from).collect();
    fields[15] = (fields[15].parse::<i64>().unwrap() + 1).to_string();
    *row = fields.join(",");
    let result = measure::evaluate(Cap::Ten, &raw.steps[0].block, &raw.plan.schedule);
    assert_eq!(result.label(), "L");
    fs::write(&file, serde_json::to_vec_pretty(&raw)?)?;
    assert!(matches!(verify(&dir, &trusted), Err(Error::Integrity)));

    raw.steps[0].block.rows[2] = original;

    for _ in 0..2 {
        raw.steps[0].block.rows.pop();
        fs::write(&file, serde_json::to_vec_pretty(&raw)?)?;
        assert!(matches!(verify(&dir, &trusted), Err(Error::Integrity)));
    }

    Ok(())
}

#[test]
fn an_intact_failed_process_is_a_verified_invalid_comparison() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("failure");
    let (raw, finding) = Kit::load()?.run("B", "t01", "t19")?;
    let trusted = record::save(&dir, &raw, &finding)?;
    let (_, replay) = verify(&dir, &trusted)?;
    assert_eq!(replay.decision, "INVALID comparison");
    assert!(matches!(
        replay.observations[0].measurement,
        measure::Measurement::Invalid("process failed")
    ));
    assert!(replay.contradicted_by.is_empty());
    assert_eq!(replay.launch_equivalents, 26);
    Ok(())
}

#[test]
fn recompute_the_choice_and_decision_even_when_both_probes_would_pass() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("run");
    let kit = Kit::load()?;
    let (mut raw, finding) = kit.run("A", "t01", "t04")?;
    let trusted = record::save(&dir, &raw, &finding)?;
    let decision = dir.join("decision.json");
    fs::write(
        &decision,
        fs::read_to_string(&decision)?.replace("CONFIRM cap-10", "KEEP 50"),
    )?;
    assert!(matches!(verify(&dir, &trusted), Err(Error::Mismatch)));
    fs::remove_file(decision)?;

    // Give replay a matching checksum for inconsistent records. It must
    // independently reject the scores, the alternative order and overrun.
    let check = |raw: &record::Record| -> Result<()> {
        let bytes = serde_json::to_vec_pretty(raw)?;
        fs::write(dir.join("record.json"), &bytes)?;
        assert!(matches!(
            verify(&dir, &digest(&bytes)),
            Err(Error::Mismatch)
        ));
        Ok(())
    };

    raw.choice.largest_groups.insert("cap-10".into(), 2);
    check(&raw)?;
    raw.choice.largest_groups.insert("cap-10".into(), 1);
    let (other, _) = kit.run("B", "t01", "t04")?;
    raw.steps.extend(other.steps);
    check(&raw)?;
    raw.steps.remove(0);
    raw.choice = other.choice;
    check(&raw)
}

#[test]
fn even_a_matching_checksum_cannot_change_the_rule_schedule_or_public_facts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (record, _) = Kit::load()?.run("A", "t05", "t04")?;
    let saved = serde_json::to_value(&record)?;

    for pointer in [
        "/plan/rule",
        "/plan/schedule",
        "/plan/columns",
        "/public/pair_rule/P",
        "/public/prior_evidence/observations/0/median_gap_cpu_us",
    ] {
        let mut changed = saved.clone();
        *changed.pointer_mut(pointer).unwrap() = "changed".into();
        let bytes = serde_json::to_vec_pretty(&changed)?;
        fs::write(dir.path().join("record.json"), &bytes)?;
        assert!(verify(dir.path(), &digest(&bytes)).is_err(), "{pointer}");
    }

    Ok(())
}
