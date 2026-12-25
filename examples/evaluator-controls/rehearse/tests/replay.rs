//! Reopen copied fixture evidence after all live state has gone away.

use super::*;
use crate::experiment::controls::{Activity, IoCause, Outcome};
use crate::experiment::evaluator_controls::{RECORDED, SUMS, Saved, record, verify};

const FILES: [&str; 3] = ["sweep.json", "reversal.json", "originals.json"];

fn copy_recording(dir: &Path, copy: &Path) {
    for file in FILES.into_iter().chain([SUMS]) {
        fs::copy(dir.join(file), copy.join(file)).unwrap();
    }
}

fn swap_and_reindex(source: &Path) {
    let copy = tempfile::tempdir().unwrap();
    let mut sums = String::new();

    for (name, from) in FILES.into_iter().zip([FILES[1], FILES[0], FILES[2]]) {
        let bytes = fs::read(source.join(from)).unwrap();
        fs::write(copy.path().join(name), &bytes).unwrap();
        sums.push_str(&format!("{}  {name}\n", digest(&bytes)));
    }

    fs::write(copy.path().join(SUMS), &sums).unwrap();
    assert!(matches!(
        verify(copy.path(), &digest(sums.as_bytes())),
        Err(Error::Invalid("recorded plan for this domain"))
    ));
}

#[test]
fn reindexing_swapped_domains_cannot_relabel_either_generation() {
    swap_and_reindex(Path::new(RECORDED));

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("linked");
    let pins = simulated();
    let trusted = record(&dir, &pins, "test-", |request, _| {
        Output::not_started(Status::Timeout).encode(&pins, request, None)
    })
    .unwrap();
    verify(&dir, &trusted).unwrap();
    swap_and_reindex(&dir);
}

/// Only its length limits an attempt ID, and a file can choose the prefix.
#[test]
fn a_line_break_in_an_attempt_adds_no_row() {
    let screen = |prefix: &str| {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("linked");
        let pins = simulated();
        let trusted = record(&dir, &pins, prefix, |request, _| {
            Output::not_started(Status::Timeout).encode(&pins, request, None)
        })
        .unwrap();
        verify(&dir, &trusted).unwrap()
    };

    let forged = screen("x\u{1b}[2J\nPASSED THE LISTED CONTROLS · ");
    assert_eq!(forged.lines().count(), screen("x").lines().count());
    assert!(!forged.contains('\u{1b}'));
    assert!(forged.contains(
        "\nBuild           x\\u{1b}[2J\\nPASSED THE LISTED CONTROLS · originals-b1 · timeout"
    ));
}

#[test]
fn a_copy_distinguishes_preparation_from_launch_failure() {
    let copy = tempfile::tempdir().unwrap();
    let trusted = {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("linked");
        let missing = temp.path().join("private-tool-name");
        let mut go = Go::new(missing.clone(), OsString::new(), Instant::now() + BUDGET).unwrap();
        let mut gone = Go::new(missing, OsString::new(), Instant::now() + BUDGET).unwrap();
        fs::remove_dir(gone.root.path()).unwrap();
        let pins = simulated();
        let trusted = record(&dir, &pins, "", |request, data| {
            assert!(request.input_sha256.is_none());

            let host = if request.attempt == "sweep-1" {
                &mut gone
            } else {
                &mut go
            };

            host.dispatch(&pins, request, data)
        })
        .unwrap();

        copy_recording(&dir, copy.path());
        trusted
    };

    let report = verify(copy.path(), &trusted).unwrap();
    assert!(report.contains("sweep-1 · io_error · cleanup not_started · prepare build: not found"));
    assert!(report.contains("sweep-19 · io_error · cleanup not_started · launch: not found"));
    assert!(report.contains("originals-b1 · io_error · cleanup not_started · launch: not found"));
    assert!(!report.contains("PASSED THE LISTED CONTROLS"));

    for file in FILES {
        let saved = fs::read_to_string(copy.path().join(file)).unwrap();
        assert!(!saved.contains("private-tool-name"));
    }
}

#[test]
fn losing_the_executable_between_trials_keeps_the_first_mismatch() {
    use std::os::unix::fs::PermissionsExt;

    let copy = tempfile::tempdir().unwrap();
    let trusted = {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("linked");
        let mut go = Go::new(
            temp.path().join("unused"),
            OsString::new(),
            Instant::now() + BUDGET,
        )
        .unwrap();
        let built = tempfile::tempdir_in(go.root.path()).unwrap().keep();
        let exe = built.join("program");
        fs::write(&exe, format!("#!/bin/sh\n{}\n", first_answer(true))).unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let pins = simulated();
        let trusted = record(&dir, &pins, "", |request, data| {
            if request.attempt == "sweep-1" {
                go.built = Some(built.clone());
                let done = process::Capture::stopped(process::Status::Exit(0));
                return Output::captured(done, Cleanup::Confirmed).encode(
                    &pins,
                    request,
                    Some(artifact_digest(&built)?),
                );
            }

            if request.input_sha256.is_none() {
                return Output::not_started(Status::Timeout).encode(&pins, request, None);
            }

            if request.attempt == "sweep-3" {
                fs::remove_file(&exe)?;
            }

            go.dispatch(&pins, request, data)
        })
        .unwrap();
        copy_recording(&dir, copy.path());
        trusted
    };

    let saved = Saved::open(copy.path(), &trusted).unwrap();
    let replay = &saved.replays[0].1;
    let first = replay
        .findings
        .iter()
        .find(|f| f.program == "corrected")
        .unwrap();
    assert_eq!(first.outcome(), Outcome::Failed);
    assert_eq!(first.decisive.as_deref(), Some("baseline"));
    let runs = &replay.observations["corrected"].runs;
    let Activity::Recorded(baseline, notes) = &runs["baseline"] else {
        panic!("missing first trial");
    };
    assert_eq!(notes.io, None);

    for case in ["reordered", "tree-absent-label"] {
        let Activity::Recorded(record, notes) = &runs[case] else {
            panic!("missing refused trial");
        };
        assert_eq!(notes.io, Some(IoFailure::VerifyArtifact(IoCause::NotFound)));
        assert_eq!(record.artifact_sha256, baseline.artifact_sha256);
        assert_eq!(record.cleanup, Cleanup::NotStarted);
        assert_eq!(record.status, Status::IoError);
        assert!(record.stdout.is_empty() && record.stderr.is_empty());
    }

    let report = verify(copy.path(), &trusted).unwrap();
    assert!(
        report
            .contains("sweep-3 · io_error · cleanup not_started · verify run artifact: not found")
    );
}

#[test]
fn missing_build_artifact_keeps_the_build_streams_and_prevents_trials() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir().unwrap();
    let tool = temp.path().join("compiler");
    fs::write(&tool, "#!/bin/sh\nprintf progress\nprintf note >&2\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).unwrap();
    let mut go = Go::new(tool, OsString::new(), Instant::now() + BUDGET).unwrap();
    let dir = temp.path().join("linked");
    let pins = simulated();
    let trusted = record(&dir, &pins, "", |request, data| {
        assert!(request.input_sha256.is_none());
        go.dispatch(&pins, request, data)
    })
    .unwrap();
    drop(go);

    let saved = Saved::open(&dir, &trusted).unwrap();
    let build = &saved.replays[0].1.observations["corrected"].build;
    let Activity::Recorded(record, notes) = build else {
        panic!("expected a completed compiler invocation");
    };
    assert_eq!(notes.io, Some(IoFailure::ReadArtifact(IoCause::NotFound)));
    assert_eq!(record.stdout, b"progress");
    assert_eq!(record.stderr, b"note");
    assert!(record.artifact_sha256.is_none());
    assert!(
        verify(&dir, &trusted)
            .unwrap()
            .contains("read build artifact: not found")
    );
}

#[test]
fn collection_failure_retains_raw_prefixes_and_redacts_unknown_messages() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("linked");
    let pins = simulated();
    let trusted = record(&dir, &pins, "", |request, _| {
        let done = match request.input_sha256 {
            None => process::Capture::stopped(process::Status::Exit(0)),
            Some(_) => process::Capture {
                status: process::Status::Io("private diagnostic (os error 2)".into()),
                stdout: vec![255],
                stderr: vec![0, 1],
            },
        };

        Output::captured(done, Cleanup::Confirmed).encode(&pins, request, Some(digest(b"binary")))
    })
    .unwrap();

    let saved = Saved::open(&dir, &trusted).unwrap();
    let replay = &saved.replays[0].1;
    assert!(
        replay
            .findings
            .iter()
            .all(|f| f.outcome() == Outcome::Incomplete)
    );
    let trial = &replay.observations["corrected"].runs["baseline"];
    let Activity::Recorded(record, notes) = trial else {
        panic!("expected a recorded trial");
    };
    assert_eq!(notes.io, Some(IoFailure::Collect(IoCause::Other)));
    assert_eq!(record.stdout, [255]);
    assert_eq!(record.stderr, [0, 1]);
    assert!(
        verify(&dir, &trusted)
            .unwrap()
            .contains("collect output: other I/O error")
    );

    for file in FILES {
        assert!(
            !fs::read_to_string(dir.join(file))
                .unwrap()
                .contains("private diagnostic")
        );
    }
}
