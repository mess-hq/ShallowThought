//! The opt-in demonstration on a real host. It compiles and runs only the
//! reviewed fixtures, against files, sockets and ports made for this run.
//! Each exercise prints one JSON line with the record and its evidence.

mod boundary;
pub(super) mod stage;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::{Signal, kill_process, test_kill_process};
use serde_json::json;

use super::super::backend::Event;
use super::super::toolchain::Toolchain;
use super::double::Bench;
use super::pins::{BROKEN, LIMITS, TRIAL};
use super::{CLEAN, at_least_one, ending};
use crate::experiment::bundle::digest;
use crate::experiment::execution::{Cleanup, Limits, Status};
use stage::{Stage, building, prepare, running};

const LIMITED: (Status, Option<u32>, Cleanup) = (Status::ResourceLimit, None, Cleanup::Confirmed);
const TIMEOUT: (Status, Option<u32>, Cleanup) = (Status::Timeout, None, Cleanup::Confirmed);
const REFUSED: (Status, Option<u32>, Cleanup) = (Status::Unavailable, None, Cleanup::NotStarted);

#[test]
#[ignore = "explicit isolated Go build and run of reviewed fixtures on macOS"]
fn reviewed_fixtures_build_and_run_inside_the_boundary() {
    // Finish the line libtest has started, so that every record has its own.
    println!();
    let root = tempfile::tempdir().unwrap();
    let toolchain = prepare(root.path());
    let host = Command::new("/usr/bin/sw_vers").output().unwrap().stdout;
    println!(
        "{}",
        json!({
            "host": String::from_utf8(host).unwrap(),
            "toolchain": toolchain.identity(),
        })
    );
    let mut stage = Stage::new(toolchain, root.path());
    assert_eq!(stage.pins, stage.runner.installed());

    one_build_and_two_trials(&mut stage);
    boundary::holds(&mut stage, root.path());
    a_build_is_bounded(&mut stage);
    a_run_is_bounded(&mut stage);
    refusals_launch_nothing(&mut stage);
    cancellation_reaches_both_phases(&mut stage);
    assert!(stage.runner.blocked().is_none());
}

/// Seatbelt cannot be nested, so inside any other sandbox this host really
/// does lack the boundary. Nothing may run, not even a simulated tool.
#[test]
#[ignore = "explicit check of the real refusal where the sandbox is unavailable"]
fn a_host_that_cannot_apply_the_policy_launches_nothing() {
    const INSIDE: &str = "THO_ISOLATED_NESTED";

    if std::env::var_os(INSIDE).is_none() {
        let name = "a_host_that_cannot_apply_the_policy_launches_nothing";
        let status = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", "(version 1)(allow default)"])
            .arg(std::env::current_exe().unwrap())
            .args([name, "--ignored", "--nocapture"])
            .env(INSIDE, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    println!();
    let bench = Bench::new(&[]);
    let toolchain = Toolchain::open(&bench.root.path().join("toolchain")).unwrap();
    let mut stage = Stage::new(toolchain, bench.root.path());
    stage.pins = stage.runner.installed();
    let built = stage.build("sandbox unavailable", TRIAL, building());
    assert_eq!(ending(&built.record), REFUSED);
    assert!(built.artifact.is_none());
    assert_eq!(stage.launches(), 0);
    let reason = built.evidence.reason.unwrap();
    // Enough to tell a nested sandbox from a policy that no longer loads.
    assert!(
        reason.contains("the policy probe on macOS build"),
        "{reason}"
    );
    assert!(reason.contains("sandbox_apply"), "{reason}");
}

fn one_build_and_two_trials(stage: &mut Stage) {
    let artifact = stage.artifact("one build", TRIAL);

    for (n, status) in [(0, "fails"), (1, "holds")] {
        let input = json!({ "n": n });
        let ran = stage.run("one trial", &artifact, &input, running());
        assert_eq!(ending(&ran.record), CLEAN);
        assert_eq!(
            ran.record.input_sha256,
            Some(digest(input.to_string().as_bytes()))
        );
        assert_eq!(
            ran.record.artifact_sha256.as_deref(),
            Some(artifact.sha256())
        );
        let expected = format!(
            r#"{{"checks":[{{"name":"positive","status":"{status}","observations":["n"]}}]}}"#
        );
        assert_eq!(ran.record.stdout, expected.as_bytes());
        assert_eq!(ran.record.stderr, b"scratch held 0 bytes");
        assert!(ran.record.cpu_ms.is_some() && ran.record.peak_bytes.is_some());
    }

    // The same bytes come out again, under another handle.
    let again = stage.artifact("the same build again", TRIAL);
    assert_eq!(again.sha256(), artifact.sha256());
    again.dispose().unwrap();
    artifact.dispose().unwrap();
}

fn a_build_is_bounded(stage: &mut Stage) {
    let broken = stage.build("compiler error", BROKEN, building());
    assert_eq!(
        ending(&broken.record),
        (Status::Exit, Some(2), Cleanup::Confirmed)
    );
    let words = String::from_utf8(broken.record.stdout.clone()).unwrap();
    assert!(words.starts_with("evaluator.go:6:2: undefined"), "{words}");
    assert!(broken.artifact.is_none());

    // The same words, exactly at the cap and one byte beyond it.
    let length = u64::try_from(words.len()).unwrap();

    for (cap, status) in [(length, Status::Exit), (length - 1, Status::OutputLimit)] {
        let limits = Limits {
            stdout_bytes: at_least_one(cap),
            ..building()
        };
        let built = stage.build("compiler output cap", BROKEN, limits);
        assert_eq!(built.record.status, status);
        assert_eq!(built.record.truncated, status == Status::OutputLimit);
    }

    let usual = building();
    let cases = [
        (
            "build memory",
            LIMITED,
            Limits {
                memory_bytes: at_least_one(8 << 20),
                ..usual
            },
        ),
        (
            "build cpu",
            LIMITED,
            Limits {
                cpu_ms: at_least_one(30),
                ..usual
            },
        ),
        (
            "build scratch",
            (Status::Exit, Some(2), Cleanup::Confirmed),
            Limits {
                scratch_bytes: at_least_one(1 << 20),
                ..usual
            },
        ),
        (
            "build processes",
            REFUSED,
            Limits {
                processes: at_least_one(4),
                ..usual
            },
        ),
    ];

    for (exercise, expected, limits) in cases {
        let built = stage.build(exercise, TRIAL, limits);
        assert_eq!(ending(&built.record), expected, "{exercise}");
        assert!(built.artifact.is_none(), "{exercise}");

        if let Some(used) = built.evidence.scratch_bytes {
            assert!(used <= limits.scratch_bytes.get(), "{exercise}");
        }
    }

    // A compiler that has started and cannot finish, however fast the host.
    stage.hook(|event| {
        if let Event::Running(pid) = event {
            kill_process(pid, Signal::STOP).unwrap();
        }
    });
    let limits = Limits {
        wall_ms: at_least_one(1_500),
        ..usual
    };
    let built = stage.build("build wall", TRIAL, limits);
    stage.unhook();
    assert_eq!(ending(&built.record), TIMEOUT);
    assert_eq!(built.evidence.launches[0].reached, Some(true));
}

fn a_run_is_bounded(stage: &mut Stage) {
    let artifact = stage.artifact("limits build", LIMITS);
    let ask = |action: &str, count: u32| json!({ "do": action, "count": count });
    let exit = |code| (Status::Exit, Some(code), Cleanup::Confirmed);
    let output = (Status::OutputLimit, None, Cleanup::Confirmed);

    for (action, count, expected) in [
        ("exit", 0, CLEAN),
        ("exit", 7, exit(7)),
        ("raw", 0, CLEAN),
        ("stdout", 256, CLEAN),
        ("stdout", 257, output),
        ("stderr", 256, CLEAN),
        ("stderr", 257, output),
        ("cpu", 0, LIMITED),
        ("memory", 16, CLEAN),
        ("memory", 256, LIMITED),
        ("reusable", 16, CLEAN),
        ("reusable", 256, LIMITED),
    ] {
        let ran = stage.run(action, &artifact, &ask(action, count), running());
        assert_eq!(ending(&ran.record), expected, "{action} {count}");
        assert!(ran.record.stdout.len() <= 256 && ran.record.stderr.len() <= 256);
        assert_eq!(ran.record.truncated, expected == output);

        if action == "raw" {
            assert_eq!(ran.record.stdout, [255]);
        }
    }

    // Denied operations are the program's to handle. The record says what the
    // program did next, and scratch never holds more than its limit.
    for (count, said) in [(4096, "wrote 4096: <nil>\n"), (4097, "file too large\n")] {
        let ran = stage.run("scratch", &artifact, &ask("scratch", count), running());
        assert_eq!(ending(&ran.record), CLEAN);
        assert!(
            String::from_utf8(ran.record.stdout)
                .unwrap()
                .ends_with(said)
        );
        assert_eq!(ran.evidence.scratch_bytes, Some(4096));
    }

    // The length would not show reserved blocks. The disk space does.
    let ran = stage.run("reserve", &artifact, &ask("reserve", 1 << 26), running());
    assert_eq!(ran.record.stdout, b"reserve: operation not permitted\n");
    assert_eq!(ran.evidence.scratch_allocated, Some(0));

    let ran = stage.run("protect", &artifact, &ask("protect", 256), running());
    assert_eq!(ran.record.stdout, b"protect: operation not permitted\n");

    // Known to be open: the limit does not stop it. The guide says what it holds.
    let ran = stage.run("unmap", &artifact, &ask("unmap", 128), running());
    assert_eq!(ran.record.stdout, b"unmap: <nil>\n");
    assert!(ran.record.peak_bytes.unwrap() < running().memory_bytes.get());

    // Every descriptor holds some memory of the kernel's.
    let ran = stage.run("files", &artifact, &ask("files", 1000), running());
    let said = String::from_utf8(ran.record.stdout).unwrap();
    assert!(said.ends_with(": too many open files\n"), "{said}");

    // The launcher alone needs more than this. Only the program is held to it.
    let tight = Limits {
        memory_bytes: at_least_one(1 << 20),
        ..running()
    };
    let ran = stage.run("least memory", &artifact, &ask("exit", 0), tight);
    assert_eq!(ending(&ran.record), LIMITED);
    assert_eq!(ran.evidence.launches[0].reached, Some(true));

    let ran = stage.run("fork", &artifact, &ask("fork", 0), running());
    assert_eq!(ran.record.stdout, b"fork: operation not permitted\n");

    // Both ways out of the memory limit are closed, so it still applies.
    let ran = stage.run("reexec", &artifact, &ask("reexec", 256), running());
    assert_eq!(ending(&ran.record), LIMITED);
    let denied = "self: operation not permitted\nlauncher: operation not permitted\n";
    assert_eq!(ran.record.stdout, denied.as_bytes());

    let hurried = Limits {
        wall_ms: at_least_one(1_500),
        ..running()
    };
    let ran = stage.run("wall", &artifact, &ask("wait", 0), hurried);
    assert_eq!(ending(&ran.record), TIMEOUT);
    assert_eq!(ran.record.stdout, b"{\"checks\":[]}\n");
}

fn refusals_launch_nothing(stage: &mut Stage) {
    let artifact = stage.artifact("refusals build", TRIAL);
    let (launches, current) = (stage.launches(), stage.pins.clone());
    let input = json!({ "n": 0 });

    stage.pins.policy = "earlier".into();
    let built = stage.build("stale policy", TRIAL, building());
    let ran = stage.run("stale policy", &artifact, &input, running());
    assert_eq!(ending(&built.record), REFUSED);
    assert_eq!(ending(&ran.record), REFUSED);
    stage.pins = current;

    let built = stage.build("unreviewed source", "package main", building());
    assert_eq!(ending(&built.record), REFUSED);

    let remaining = std::mem::replace(&mut stage.remaining, Duration::ZERO);
    let ran = stage.run("expired deadline", &artifact, &input, running());
    let expired = (Status::Timeout, None, Cleanup::NotStarted);
    assert_eq!(ending(&ran.record), expired);
    stage.remaining = remaining;

    let path = artifact.path();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&path, "changed").unwrap();
    let ran = stage.run("changed artifact", &artifact, &input, running());
    assert_eq!(ending(&ran.record), REFUSED);
    assert_eq!(stage.launches(), launches);
}

fn cancellation_reaches_both_phases(stage: &mut Stage) {
    let cancelled = (Status::Cancelled, None, Cleanup::Confirmed);
    let artifact = stage.artifact("cancellation build", LIMITS);
    let earlier = stage.run(
        "before cancellation",
        &artifact,
        &json!({ "do": "raw" }),
        running(),
    );

    // Hold the compiler where its own image has just started. It is owned,
    // alive and unable to finish when the cancellation arrives.
    let owned = Arc::new(Mutex::new(Vec::new()));
    let (cancel, seen) = (Arc::clone(&stage.cancel), Arc::clone(&owned));
    stage.hook(move |event| {
        if let Event::Running(pid) = event {
            kill_process(pid, Signal::STOP).unwrap();
            seen.lock().unwrap().push(pid);
            cancel.store(true, Ordering::Relaxed);
        }
    });
    let built = stage.build("cancel a build", TRIAL, building());
    assert_eq!(ending(&built.record), cancelled);
    assert_eq!(built.evidence.launches.len(), 1);
    assert_eq!(built.evidence.launches[0].reached, Some(true));
    assert!(built.artifact.is_none());

    // Until somebody withdraws the cancellation, nothing else starts.
    let refused = stage.run(
        "after cancellation",
        &artifact,
        &json!({ "do": "raw" }),
        running(),
    );
    let not_started = (Status::Cancelled, None, Cleanup::NotStarted);
    assert_eq!(ending(&refused.record), not_started);
    stage.cancel.store(false, Ordering::Relaxed);

    let (cancel, seen) = (Arc::clone(&stage.cancel), Arc::clone(&owned));
    stage.hook(move |event| match event {
        Event::Started(pid) => seen.lock().unwrap().push(pid),
        Event::Output(_) => cancel.store(true, Ordering::Relaxed),
        Event::Running(_) => {}
    });
    let ran = stage.run(
        "cancel a run",
        &artifact,
        &json!({ "do": "wait" }),
        running(),
    );
    assert_eq!(ending(&ran.record), cancelled);
    assert_eq!(ran.record.stdout, b"{\"checks\":[]}\n");
    stage.unhook();
    stage.cancel.store(false, Ordering::Relaxed);

    let owned = owned.lock().unwrap();
    assert_eq!(owned.len(), 2);
    assert!(
        owned
            .iter()
            .all(|&pid| test_kill_process(pid) == Err(Errno::SRCH))
    );

    let after = stage.run(
        "reuse after cleanup",
        &artifact,
        &json!({ "do": "raw" }),
        running(),
    );
    assert_eq!(ending(&after.record), CLEAN);
    assert_eq!(earlier.record.stdout, after.record.stdout);
}
