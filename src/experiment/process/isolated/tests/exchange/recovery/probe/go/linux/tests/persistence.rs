//! Fail on opposite sides of the gate, before replacing the saved guard.

use super::*;

#[test]
fn release_save_failure_keeps_the_compiler_gate_unknown() {
    exercise_cut(Cut::ReleaseSave);
}

pub(super) fn save_prefix(dir: &Path, guard: &Guard, rig: &Rig, rejected: &mut bool) -> Result<()> {
    let step = guard.rows.last().and_then(|row| row.steps.last());

    match (rig.leaf.cut, step) {
        (Cut::Save, Some(step)) if step.spawned.is_some() => {
            assert_eq!(rig.sends.load(Ordering::Acquire), 0);
        }
        (Cut::ReleaseSave, Some(step)) if step.released.is_some() => {
            assert_eq!(rig.sends.load(Ordering::Acquire), 1);
            assert!(step.executed_sha256.is_none());
            let saved: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS))?)?;
            let pid = &saved.rows[0].steps[0];
            assert!(pid.spawned.is_some() && pid.released.is_none());
            assert_eq!(pid.spawned, step.spawned);
        }
        _ => return save(dir, PROGRESS, &serde_json::to_vec(guard)?),
    }

    // The controller maps a thread panic to a launch error. Require the
    // test thread to see that we actually reached the intended fault.
    *rejected = true;
    Err(Error::Interrupted)
}

pub(super) fn verify_child(cut: Cut, trial: &Host<'_>, result: &Result<()>) {
    if cut != Cut::ReleaseSave {
        return;
    }

    assert!(matches!(result, Err(Error::Interrupted)));
    let step = &trial.guard.rows[0].steps[0];
    assert!(step.reaped.is_some());
    let pid = rustix::process::Pid::from_raw(step.spawned.unwrap()).unwrap();
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    assert!(matches!(
        waitid(WaitId::Pid(pid), options),
        Err(rustix::io::Errno::CHILD)
    ));
}

pub(super) fn verify_reopens(dir: &Path) {
    let guard = read(&dir.join(PROGRESS)).unwrap();
    let journal = read(&dir.join(journal::NAME)).unwrap();

    let reopen = || {
        let saved: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS)).unwrap()).unwrap();
        assert_eq!(saved.rows.len(), 1);
        let build = &saved.rows[0];
        assert_eq!(build.steps.len(), 1);
        let step = &build.steps[0];
        assert_eq!(step.program, toolchain::COMPILE);
        assert!(step.spawned.is_some() && step.released.is_none());
        assert!(step.executed_sha256.is_none() && !step.started);
        assert!(build.receipt.is_none() && saved.artifact().is_none());
        let snapshot = Snapshot::inspect(dir).unwrap();
        let check = snapshot.current().unwrap();
        assert!(!snapshot.damaged && check.held());
        assert_eq!(check.groups, [Vec::<i32>::new()]);
        assert_eq!(check.unresolved(), Some(build.attempt.as_str()));
        assert!(check.records.is_empty() && check.bundle.is_none());
        let summary = inspect(dir).unwrap();
        assert!(summary.starts_with("HOLD"));
        let counts = "1 confirmed spawn · 0 confirmed releases · compiler release unknown \
                      · 0/4 confirmed exec · 0/3 receipts";
        assert!(summary.contains(counts), "{summary}");
        assert!(summary.contains("build · 0 Started · no receipt · charge possible"));
        assert!(summary.contains("n-is-0 · 0 Started · unstarted"));
        assert!(summary.contains("n-is-1 · 0 Started · unstarted"));
        assert!(summary.contains("no retry"));
        summary
    };

    assert_eq!(reopen(), reopen());
    assert!(!dir.join("link.reached").exists() && !dir.join("artifact.reached").exists());
    let mut writer = Writer::open(dir).unwrap();
    let plan = exercise::plan(b"barriers");
    assert!(matches!(
        writer.claim(plan.manifest().unwrap(), vec![], 1),
        Err(Error::Held)
    ));
    drop(writer);
    assert_eq!(guard, read(&dir.join(PROGRESS)).unwrap());
    assert_eq!(journal, read(&dir.join(journal::NAME)).unwrap());
}
