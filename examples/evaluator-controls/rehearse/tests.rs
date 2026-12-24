mod replay;

use super::*;
use crate::experiment::controls::IoCause;

fn shell(deadline: Instant) -> (Go, PathBuf) {
    let go = Go::new("/absent/go".into(), OsString::new(), deadline).unwrap();
    let built = tempfile::tempdir_in(go.root.path()).unwrap();
    std::os::unix::fs::symlink("/bin/sh", built.path().join("program")).unwrap();
    (go, built.keep())
}

#[test]
fn a_program_receives_its_record_and_nothing_else() {
    let (mut go, built) = shell(Instant::now() + BUDGET);
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let output = go.bounded(
        &built,
        "echo $# ${CARGO_MANIFEST_DIR-unset} *; echo note >&2; exit 3",
        RUN,
    );
    assert_eq!(output.status, Status::Exit);
    assert_eq!(output.code, Some(3));
    assert_eq!(output.stdout, b"0 unset *\n");
    assert_eq!(output.stderr, b"note\n");
}

#[test]
fn an_unreadable_ending_is_never_given_another_number() {
    use process::Status::{Exit, Signal};

    for status in [Exit(-1), Signal(-9), Signal(0)] {
        let output = Output::captured(process::Capture::stopped(status), Cleanup::Confirmed);
        assert_eq!((output.status, output.code), (Status::IoError, None));
        assert_eq!(output.io, Some(IoFailure::Collect(IoCause::Other)));
    }
}

#[test]
fn a_run_past_any_limit_gives_no_answer() {
    let (mut go, built) = shell(Instant::now() + BUDGET);
    let short = Duration::from_millis(200);
    let spin = go.bounded(&built, "while :; do :; done", short);
    assert_eq!(
        (spin.status, spin.elapsed_ms >= 200),
        (Status::Timeout, true)
    );

    let flood = go.bounded(&built, "while :; do echo xxxxxxxxxxxxxxxx; done", RUN);
    assert_eq!(flood.status, Status::OutputLimit);
    assert!(flood.truncated);
    assert_eq!(flood.stdout.len(), LIMIT);

    let (mut spent, built) = shell(Instant::now());
    let late = spent.bounded(&built, "echo late", RUN);
    assert_eq!(late.cleanup, Cleanup::NotStarted);
}

#[test]
fn a_missing_go_leaves_the_real_run_open() {
    let (mut go, _) = shell(Instant::now() + BUDGET);
    assert!(matches!(go.pins(), Err(Error::NoGo)));
    let (build, artifact) = go.build("package main");
    assert_eq!(build.status, Status::IoError);
    assert_eq!(build.cleanup, Cleanup::NotStarted);
    assert!(artifact.is_none() && go.built.is_none());
}

#[test]
fn a_changed_build_flag_or_go_setting_refuses_the_recipe() {
    verify_build_settings(&BUILD_ARGS, &GO_ENV).unwrap();
    let mut args = BUILD_ARGS;
    args[1] = "-v";
    assert!(matches!(
        verify_build_settings(&args, &GO_ENV),
        Err(Error::Recipe)
    ));
    let mut env = GO_ENV;
    env[0].1 = "changed";
    assert!(matches!(
        verify_build_settings(&BUILD_ARGS, &env),
        Err(Error::Recipe)
    ));
}

// Reap the shell before losing the answer to the cleanup probe. Keep the
// streams the supervisor did return, including the non-UTF-8 prefix.
fn lose_cleanup(
    local: &mut Local,
    running: Running,
) -> std::result::Result<process::Capture, Lost> {
    let partial = local.finish(running)?;
    Err(Lost {
        source: std::io::Error::other("cannot confirm child process group cleanup"),
        partial: Some(partial),
    })
}

fn simulated() -> Pins {
    let mut pins = selected("simulated shell fixture");
    pins.mode = Mode::Simulated;
    pins
}

fn first_answer(wrong: bool) -> String {
    use serde_json::{Value, json};

    let cases: Value =
        serde_json::from_str(super::super::DOMAINS[0].cases.read().unwrap()).unwrap();
    let first = &cases["cases"][0];
    assert_eq!(first["id"], "baseline");
    let mut response = json!({"version":1,"checks":first["expected"]});

    if wrong {
        let check = response["checks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|check| check["name"] == "tree_frames_distinguishable")
            .unwrap();
        check["state"] = "fails".into();
    }

    let answer = response.to_string();
    assert!(!answer.contains('\''));
    format!("printf '%s' '{answer}'")
}

fn interrupt(out: &Path, wrong: bool, fail_write: bool) -> Error {
    use super::super::{SUMS, rehearse_with};

    let (mut go, built) = shell(Instant::now() + BUDGET);
    let mut launched = Vec::new();
    let first = first_answer(wrong);
    let result = rehearse_with(out, &mut go, &simulated(), "", |go, pins, request, _| {
        launched.push(request.attempt.to_owned());

        let script = match request.attempt {
            "sweep-1" => ":",
            "sweep-2" => &first,
            "sweep-3" => {
                go.finish = lose_cleanup;

                if fail_write {
                    fs::create_dir(out.join(SUMS))?;
                }

                "printf '\\377part'; printf 'note' >&2"
            }
            _ => panic!("launched more work after uncertain cleanup"),
        };

        let output = go.bounded(&built, script, RUN);
        output.encode(pins, request, Some(digest(b"simulated-artifact")))
    });

    assert_eq!(launched, ["sweep-1", "sweep-2", "sweep-3"]);
    let workspace = go.root.path().to_owned();
    drop(go);
    let error = result.unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("cannot confirm child process group cleanup"),
        "{message}"
    );
    assert!(message.contains("Workspace retained"));
    assert!(built.starts_with(&workspace) && built.join("program").is_file());
    fs::remove_dir_all(workspace).unwrap();
    error
}

#[test]
fn uncertain_second_trial_preserves_a_mismatch_or_leaves_a_match_incomplete() {
    use super::super::{SUMS, Saved, verify};
    use crate::experiment::controls::{Activity, Judgment, Outcome};

    for wrong in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("fresh");
        let error = interrupt(&out, wrong, false);
        let Error::Partial { command, .. } = error else {
            panic!("expected a verified partial result: {error}");
        };

        // Take trust from the diagnostic, then drop the entire live directory.
        let trusted = command.split_whitespace().last().unwrap();
        let copy = tempfile::tempdir().unwrap();

        for file in ["sweep.json", "reversal.json", "originals.json", SUMS] {
            fs::copy(out.join(file), copy.path().join(file)).unwrap();
        }

        drop(temp);
        let saved = Saved::open(copy.path(), trusted).unwrap();
        let replay = &saved.replays[0].1;
        let first = replay
            .findings
            .iter()
            .find(|f| f.program == "corrected")
            .unwrap();
        assert!(matches!(
            first.judgments["reordered"],
            Judgment::Incomplete(_)
        ));
        let Activity::Recorded(second, _) = &replay.observations["corrected"].runs["reordered"]
        else {
            panic!("missing interrupted attempt");
        };
        assert_eq!(second.cleanup, Cleanup::Unknown);
        assert_eq!(second.status, Status::Uncertain);
        assert_eq!(second.stdout, b"\xffpart");
        assert_eq!(second.stderr, b"note");
        assert!(second.truncated);
        let screen = verify(copy.path(), trusted).unwrap();
        assert!(screen.contains(
            "Incomplete      reordered · sweep-3 · uncertain · cleanup unknown · truncated"
        ));
        assert!(
            screen.contains("Unstarted       tree-absent-label, ")
                && screen.contains(" · cleanup unknown after sweep-3")
        );

        if wrong {
            assert_eq!(first.outcome(), Outcome::Failed);
            assert_eq!(first.decisive.as_deref(), Some("baseline"));
            assert!(screen.contains("Expected        holds · cites o1 o2"));
            assert!(screen.contains("Observed        fails · cites o1 o2"));
        } else {
            assert_eq!(first.outcome(), Outcome::Incomplete);
            assert_eq!(first.decisive.as_deref(), Some("reordered"));
            assert_eq!(first.judgments["baseline"], Judgment::Matched);
            assert!(!screen.contains("FAILED A CONTROL"));
        }

        let unstarted = saved
            .replays
            .iter()
            .flat_map(|(_, r)| &r.findings)
            .flat_map(|f| f.judgments.values())
            .filter(|j| matches!(j, Judgment::Unstarted(_)))
            .count();
        assert_eq!(unstarted, 81);
        assert_eq!(saved.originals.len(), 8);
        assert!(
            saved
                .originals
                .iter()
                .all(|r| r.output.is_none() && r.comparison.is_err())
        );
        damage_earlier_capture(copy.path(), trusted);
    }
}

fn damage_earlier_capture(dir: &Path, trusted: &str) {
    use super::super::{controls, verify};
    let path = dir.join("sweep.json");
    let text = fs::read_to_string(&path).unwrap();

    for (before, after, problem) in [
        (
            r#""sweep-2":{"recorded""#,
            r#""deleted":{"recorded""#,
            "missing execution record",
        ),
        (
            r#""sweep-4":{"unstarted""#,
            r#""deleted":{"unstarted""#,
            "missing stop reason",
        ),
        (
            "cleanup unknown after sweep-3",
            "other reason",
            "missing stop reason",
        ),
    ] {
        let changed = text.replacen(before, after, 1);
        assert_ne!(changed, text);
        let bytes = changed.as_bytes();
        fs::write(&path, bytes).unwrap();
        assert!(verify(dir, trusted).is_err());
        let error = controls::replay(bytes, &digest(bytes)).unwrap_err();
        assert!(error.to_string().contains(problem), "{error}");
    }
}

#[test]
fn a_failed_index_write_cannot_advertise_a_replay() {
    let temp = tempfile::tempdir().unwrap();
    let error = interrupt(&temp.path().join("new"), true, true);
    assert!(matches!(error, Error::Unavailable { .. }));
    assert!(error.to_string().contains("replay unavailable"));
    assert!(!error.to_string().contains("Replay with"));
}

#[test]
fn losing_a_build_or_an_original_stops_the_entire_rehearsal() {
    use super::super::{Saved, rehearse_with, verify, wrapper::Diagnostic};
    use crate::experiment::controls::Activity;

    // A private cleanup failure can provide no streams. A simulated
    // interruption after both complete suites must retain them as well.
    for stop in ["trial-sweep-1", "trial-originals-b1-r2"] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("partial with spaces");
        let (mut go, built) = shell(Instant::now() + BUDGET);
        let mut stopped = false;
        let result = rehearse_with(
            &dir,
            &mut go,
            &simulated(),
            "trial-",
            |go, pins, request, data| {
                assert!(!stopped, "extra dispatch");
                assert_eq!(
                    digest(data.as_bytes()),
                    request.input_sha256.unwrap_or(request.source_sha256)
                );
                let artifact = digest(b"stand-in");

                if request.attempt == stop {
                    stopped = true;
                    go.finish = |local, running| {
                        local.finish(running)?;
                        Err(std::io::Error::other("no private capture available").into())
                    };
                    return go.bounded(&built, ":", RUN).encode(
                        pins,
                        request,
                        request.artifact.map(str::to_owned),
                    );
                }

                let mut done = process::Capture::stopped(process::Status::Exit(0));

                if request.input_sha256.is_some() {
                    done.stdout = b"{}".to_vec();
                }

                Output::captured(done, Cleanup::Confirmed).encode(pins, request, Some(artifact))
            },
        );
        assert!(stopped);
        let workspace = go.root.path().to_owned();
        drop(go);
        fs::remove_dir_all(workspace).unwrap();
        let error = result.unwrap_err();
        assert!(matches!(error, Error::Partial { .. }));
        let displayed = format!("{:?}", Diagnostic(error));
        let trusted = displayed.split_whitespace().last().unwrap();
        let saved = Saved::open(&dir, trusted).unwrap();
        let screen = verify(&dir, trusted).unwrap();
        assert!(screen.contains("uncertain · cleanup unknown · truncated"));

        if stop == "trial-sweep-1" {
            let build = &saved.replays[0].1.observations["corrected"].build;
            let Activity::Recorded(record, _) = build else {
                panic!("missing build");
            };
            assert!(record.artifact_sha256.is_none());
            assert!(record.stdout.is_empty() && record.stderr.is_empty());
            assert!(saved.originals.iter().all(|r| r.output.is_none()));
        } else {
            assert_eq!(screen.matches("FAILED A CONTROL").count(), 14);
            assert!(saved.originals[0].comparison.is_ok());
            assert!(saved.originals[1].comparison.is_err());
            assert!(saved.originals[2..].iter().all(|r| r.output.is_none()));
        }
    }
}

#[test]
fn a_digest_cannot_supply_a_handle_and_another_artifact_cannot_run() {
    let (mut go, built) = shell(Instant::now() + BUDGET);
    let input = "exit 0";
    let source = digest(b"test source");
    let bytes = digest(input.as_bytes());
    let artifact = artifact_digest(&built).unwrap();
    let request = Request {
        attempt: "only",
        source_sha256: &source,
        input_sha256: Some(&bytes),
        artifact: Some(&artifact),
    };
    assert!(matches!(
        go.dispatch(&simulated(), request, input),
        Err(Error::Invalid("build handle"))
    ));
    go.built = Some(built.clone());
    assert!(matches!(
        go.dispatch(&simulated(), request, "different input"),
        Err(Error::Drift)
    ));
    go.built = Some(built.clone());
    let program = built.join("program");
    let saved = built.join("saved");
    fs::rename(&program, &saved).unwrap();
    let refused = go.dispatch(&simulated(), request, input).unwrap();
    assert!(matches!(
        refused.notes.io,
        Some(IoFailure::VerifyArtifact(_))
    ));
    fs::rename(&saved, &program).unwrap();
    let next = Request {
        attempt: "next",
        ..request
    };
    let resumed = go.dispatch(&simulated(), next, input).unwrap();
    let run = crate::experiment::execution::Record::decode(&resumed.bytes).unwrap();
    assert!(run.clean() && resumed.notes.io.is_none());
    let other = digest(b"other");
    let wrong = Request {
        attempt: "wrong",
        artifact: Some(&other),
        ..request
    };
    assert!(matches!(
        go.dispatch(&simulated(), wrong, input),
        Err(Error::Drift)
    ));
}
