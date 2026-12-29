mod backup;
mod limits;
mod output;
mod replay;

use super::*;
use crate::experiment::execution::{Cleanup, Status};
use exercise::{
    Double::{self, *},
    capture,
};

fn observed(double: Double) -> Report {
    let root = tempfile::tempdir().unwrap();
    capture(root.path(), double).unwrap()
}

#[test]
fn successful_exchange_and_plausible_wrong_answer() {
    assert!(
        exercise::check()
            .unwrap()
            .contains("PASSED THE LISTED CONTROLS · 2/2")
    );
    let clean = observed(Correct);
    let summary = clean.summary().unwrap();
    assert!(summary.contains(r#"n-is-0 · {"n":0} · positive fails · cites n · matched"#));
    assert!(summary.contains(r#"n-is-1 · {"n": 1} · positive holds · cites n · matched"#));
    let guard = &clean.guard;
    let bundle = guard.bundle.as_ref().unwrap().as_bytes();
    let checked = controls::replay(bundle, &digest(bundle)).unwrap();
    recovery::passed(&checked, TRIAL);
    assert_eq!(
        guard.rows.iter().map(Row::groups).collect::<Vec<_>>(),
        [vec![41, 42], vec![43], vec![44]]
    );

    for (i, row) in guard.rows.iter().enumerate() {
        let receipt = row.receipt.as_ref().unwrap();
        let record = Record::decode(receipt.raw.as_bytes()).unwrap();
        assert_eq!(record.mode, Mode::Simulated);
        assert_eq!(record.artifact_sha256, guard.artifact());
        let inputs = guard.plan.candidate.inputs().0;
        let products = (exercise::OBJECT.len() + exercise::LINKED.len()) as u64;
        assert_eq!(
            receipt.diagnostics.scratch_bytes,
            Some([inputs + products, 7, 8][i])
        );
        assert_eq!(record.cpu_ms, Some([91, 70, 70][i]));
        assert_eq!(record.peak_bytes, Some(4 << 20));
    }

    let wrong = observed(WrongZero);
    let summary = wrong.summary().unwrap();
    assert!(
        summary.contains("FAILED A CONTROL · 1/2 · n-is-0"),
        "{summary}"
    );
    assert!(summary.contains("4/4 confirmed exec · 3/3 receipts"));
    assert!(summary.contains("positive holds · cites n · wrong"));
    assert!(summary.contains("Cleanup recorded · guard exit recorded"));
    let bytes = wrong.guard.bundle.unwrap();
    let checked = controls::replay(bytes.as_bytes(), &digest(bytes.as_bytes())).unwrap();
    assert!(matches!(
        recovery::finding(&checked).judgments[ZERO],
        Judgment::Mismatch(_)
    ));
    assert_eq!(recovery::trial(&checked, ZERO).stdout, HOLDS);
}

#[test]
fn only_a_clean_build_can_return_a_handle() {
    for (double, status) in [
        (CompilerFailed, Status::Exit),
        (LinkerMissing, Status::IoError),
        (LinkerSetupFailed, Status::IoError),
    ] {
        let report = observed(double);
        let summary = report.summary().unwrap();
        assert!(summary.starts_with("HOLD"));
        assert!(
            summary.contains("1/4 confirmed exec · 1/3 receipts"),
            "{double:?} · {summary}"
        );
        assert!(summary.contains("build · 1 Started · receipt verified"));
        assert_eq!(report.guard.rows.len(), 1);
        assert_eq!(summary.matches("unstarted").count(), 2);
        assert_eq!(report.guard.disposal, Some(Disposal::NoArtifact));
        let build = &report.guard.rows[0];
        let receipt = build.receipt.as_ref().unwrap();
        let record = Record::decode(receipt.raw.as_bytes()).unwrap();
        assert_eq!(record.status, status);
        assert_eq!(record.artifact_sha256, None);
        assert_eq!(record.cleanup, Cleanup::Confirmed);
        assert_eq!(record.cpu_ms, Some(70));
        assert_eq!(receipt.diagnostics.launches.len(), 1);

        if status == Status::IoError {
            let link = &build.steps[1];
            assert!(link.spawn_failed && link.spawned.is_none() && link.released.is_none());
            assert_eq!(record.stdout, b"compiler output");
            let inputs = report.guard.plan.candidate.inputs().0;
            assert_eq!(
                receipt.diagnostics.scratch_bytes,
                Some(inputs + exercise::OBJECT.len() as u64)
            );
        } else {
            assert_eq!(record.code, Some(2));
        }
    }
}

#[test]
fn missing_exec_confirmation_is_not_a_known_spawn_failure() {
    let report = observed(LostExecWitness);
    let build = &report.guard.rows[0];
    assert!(build.disposed() && !build.stopped_before_link());
    assert!(build.receipt.is_none() && report.guard.artifact().is_none());
    let summary = report.summary().unwrap();
    assert!(summary.starts_with("HOLD"));
    assert!(summary.contains("2 confirmed spawns · 2 confirmed releases · linker exec unknown · 1/4 confirmed exec · 0/3 receipts"));
    assert!(summary.contains("build · 1 Started · no receipt · charge possible"));
    assert_eq!(summary.matches("unstarted").count(), 2);
}

#[test]
fn cold_reopens_have_no_authority_even_with_a_late_result() {
    assert_eq!(
        observed(LostCounter).summary().unwrap(),
        observed(SaveFailed(41)).summary().unwrap()
    );

    for (double, groups, receipts) in [
        (LostBeforeLink, vec![vec![41]], 0),
        (LostBeforeStarted, vec![vec![41]], 0),
        (LostAfterStarted, vec![vec![41, 42]], 0),
        (LostBeforeReceipt, vec![vec![41, 42], vec![43]], 1),
        (LostCounter, vec![vec![]], 0),
        (SaveFailed(41), vec![vec![]], 0),
        (SaveFailed(42), vec![vec![41]], 0),
        (SaveFailed(43), vec![vec![41, 42], vec![]], 1),
        (SaveFailed(44), vec![vec![41, 42], vec![43], vec![]], 2),
        (ChangedCopy, vec![vec![41, 42], vec![]], 1),
    ] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let result = capture(dir, double).unwrap();
        let raw = fs::read(dir.join(journal::NAME)).unwrap();
        let a = inspect(dir).unwrap();
        let b = inspect(dir).unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("HOLD") && a.contains("charge possible"));
        let snapshot = Snapshot::inspect(dir).unwrap();
        let check = snapshot.current().unwrap();
        assert_eq!(check.groups, groups);
        assert_eq!(check.records.len(), receipts);

        if double == LostBeforeReceipt {
            assert_eq!(result.guard.disposal, Some(Disposal::Released));
            assert!(check.disposal.is_none());
            assert!(
                fs::read_dir(dir)
                    .unwrap()
                    .all(|entry| !entry.unwrap().path().is_dir())
            );
        }

        assert!(check.held() && check.bundle.is_none() && check.probe.is_none());
        let mut writer = Writer::open(dir).unwrap();
        let mut clean = observed(Correct);
        let late = clean.guard.rows[receipts].receipt.take().unwrap();
        assert!(matches!(
            writer.checkpoint(check.owner, Fact::Received(Box::new(late))),
            Err(Error::Lost)
        ));
        assert!(matches!(
            writer.claim(result.guard.manifest, vec![], 1),
            Err(Error::Held)
        ));
        drop(writer);
        assert_eq!(raw, fs::read(dir.join(journal::NAME)).unwrap());
        assert_eq!(inspect(dir).unwrap(), a);
    }
}

#[test]
fn spent_observation_and_selection_mismatches_deny_admission() {
    let root = tempfile::tempdir().unwrap();
    let report = capture(root.path(), Correct).unwrap();
    let plan = report.guard.plan;
    assert!(claim(root.path(), &plan).is_err());
    assert!(matches!(
        Writer::open(root.path())
            .unwrap()
            .claim(plan.manifest().unwrap(), vec![], 1),
        Err(Error::Spent)
    ));
    let changed: [fn(&mut Plan); 11] = [
        |p| p.preflight.cpu = false,
        |p| p.candidate.arch = "x86_64".into(),
        |p| p.candidate.instance_sha256 = digest(b"second lab"),
        |p| p.candidate.policy.preparation_environment.clear(),
        |p| p.candidate.build.revision = "b".repeat(40),
        |p| p.candidate.build.executable_sha256 = digest(b"other"),
        |p| p.candidate.toolchain = digest(b"compiler"),
        |p| p.candidate.policy.fixture_sha256 = digest(b"source"),
        |p| p.candidate.policy.recipe.push_str("-flag"),
        |p| p.candidate.policy.tasks += 1,
        |p| p.approved_sha256 = p.selection.candidate_sha256.clone(),
    ];

    for change in changed {
        let mut other = plan.clone();
        change(&mut other);
        let slot = tempfile::tempdir().unwrap();
        assert!(claim(slot.path(), &other).is_err());
        assert_eq!(fs::read_dir(slot.path()).unwrap().count(), 0);
    }
}

#[test]
fn cancellation_before_and_during_each_phase_stops_the_series() {
    for live in [false, true] {
        let report = observed(CancelLink(live));
        let [build] = &report.guard.rows[..] else {
            panic!("runs after interrupted build")
        };
        assert_eq!(build.groups().len(), 1 + usize::from(live));
        assert_eq!(build.stop, Some(Stop::Cancelled));
        let receipt = build.receipt.as_ref().unwrap();
        let record = Record::decode(receipt.raw.as_bytes()).unwrap();
        assert_eq!(record.status, Status::Cancelled);
        assert_eq!(record.artifact_sha256, None);
    }

    for index in 0..3 {
        for live in [false, true] {
            let report = observed(Cancel(index, live));
            let rows = &report.guard.rows;
            assert_eq!(rows.len(), index + 1);
            let last = &rows[index];
            assert_eq!(last.groups().len(), usize::from(live));
            let receipt = last.receipt.as_ref().unwrap();
            let record = Record::decode(receipt.raw.as_bytes()).unwrap();
            assert_eq!(record.status, Status::Cancelled);
            assert_eq!(
                record.cleanup,
                if live {
                    Cleanup::Confirmed
                } else {
                    Cleanup::NotStarted
                }
            );
            assert!(report.summary().unwrap().starts_with("HOLD"));
        }
    }
}

#[test]
fn only_the_pinned_archives_and_two_tools_contribute_to_identity() {
    let root = tempfile::tempdir().unwrap();
    let mut candidate = exercise::plan(b"tools").candidate;

    for name in candidate.files.keys() {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        if name == Path::new("VERSION") {
            fs::write(path, format!("{RELEASE}\n")).unwrap();
        } else {
            fs::write(path, name.to_str().unwrap()).unwrap();
        }
    }

    let tools = Toolchain::open(root.path()).unwrap();
    assert_eq!(candidate.files, *tools.inventory());
    assert_eq!(candidate.toolchain, tools.identity());
    fs::write(tools.program("link"), b"changed").unwrap();
    assert!(!tools.intact().unwrap());
    candidate.files = Toolchain::open(root.path()).unwrap().inventory().clone();
    assert!(!candidate.valid());
    assert!(package("vendor/golang.org/x/net/dns/dnsmessage"));

    for invalid in ["", "/abs", "../file", "std/./p", "x\ny", "x=dir"] {
        assert!(!package(invalid));
    }
}

#[test]
fn a_failed_save_poisoning_the_guard_blocks_all_disposal_and_later_receipts() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let plan = exercise::plan(b"persistence");
    let (mut writer, id) = claim(dir, &plan).unwrap();
    let mut commit = |fact| writer.checkpoint(id, fact);

    let mut save_prefix = |guard: &Guard| {
        if guard.bundle.is_some() {
            return Err(Error::Interrupted);
        }

        save(dir, PROGRESS, &serde_json::to_vec(guard)?)
    };

    let mut host = Host::new(dir, plan, &mut commit, &mut save_prefix).unwrap();
    let result = host.run(|trial, input, _| exercise::attempt(trial, input, Correct));
    assert!(matches!(result, Err(Error::Interrupted)));
    assert!(matches!(host.persist(), Err(Error::Held)));
    assert!(host.guard.disposal.is_none());
    drop(host);
    drop(writer);
    assert!(
        fs::read_dir(dir)
            .unwrap()
            .any(|entry| entry.unwrap().path().join("artifact").is_file())
    );
    let summary = inspect(dir).unwrap();
    assert_eq!(summary, inspect(dir).unwrap());
    assert!(summary.starts_with("HOLD") && summary.contains("3/3 receipts"));
    assert!(summary.contains("PASSED THE LISTED CONTROLS · 2/2"));
    assert!(summary.contains("Cleanup unconfirmed"));
    let saved: Guard = serde_json::from_slice(&read(&dir.join(PROGRESS)).unwrap()).unwrap();
    let copy = serde_json::to_vec(&Report::collect(dir, &saved.plan, None).unwrap()).unwrap();
    assert_eq!(summary, replay_file(&copy, &digest(&copy)).unwrap());
    let snapshot = Snapshot::inspect(dir).unwrap();
    assert_eq!(snapshot.current().unwrap().records.len(), 3);
    assert!(snapshot.current().unwrap().held());
}

#[test]
fn the_linker_needs_an_archive_and_runs_need_a_linux_arm64_image() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("output");

    for bad in [b"".as_slice(), b"wrong", b"!<arch>\n", &[0; 128]] {
        fs::write(&path, bad).unwrap();
        assert!(Product::archive(&path).is_err());
        assert!(Product::executable(&path).is_err());
    }

    let mut bytes = [0u8; 128];
    bytes[..8].copy_from_slice(b"!<arch>\n");
    fs::write(&path, bytes).unwrap();
    assert_eq!(Product::archive(&path).unwrap().bytes, 128);
    bytes[..8].copy_from_slice(b"\x7fELF\x02\x01\x01\x00");
    bytes[16] = 2;
    bytes[18] = 62;
    fs::write(&path, bytes).unwrap();
    assert!(Product::executable(&path).is_err());
    bytes[18] = 183;
    fs::write(&path, bytes).unwrap();
    assert_eq!(Product::executable(&path).unwrap().sha256, digest(&bytes));
}
