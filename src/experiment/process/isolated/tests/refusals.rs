//! Requests that must launch nothing, each with its own reason.

use std::fs;
use std::num::NonZeroU64;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::Ordering;
use std::time::Instant;

use super::super::policy::CEILINGS;
use super::super::record::{Cleanup, Limits, Phase, Record, Status};
use super::super::{Built, Ran};
use super::double::Bench;
use super::{at_least_one, ending};
use crate::experiment::bundle::digest;

const SOURCE: &str = "exit 0";

fn refused(record: &Record, refusal: Option<&String>, status: Status, reason: &str) {
    assert_eq!(
        ending(record),
        (status, None, Cleanup::NotStarted),
        "{reason}"
    );
    assert_eq!((record.elapsed_ms, record.cpu_ms), (0, None));
    assert!(refusal.unwrap().contains(reason), "{refusal:?}");
}

fn no_build(built: &Built, status: Status, reason: &str) {
    refused(
        &built.record,
        built.evidence.refusal.as_ref(),
        status,
        reason,
    );
    assert!(built.artifact.is_none() && built.record.artifact_sha256.is_none());
}

fn no_run(ran: &Ran, status: Status, reason: &str) {
    refused(&ran.record, ran.evidence.refusal.as_ref(), status, reason);
}

#[test]
fn unidentified_or_unreviewed_sources_are_never_compiled() {
    let mut bench = Bench::new(&[SOURCE]);
    let sha256 = digest(SOURCE.as_bytes());

    let changed = bench.build_as("b1", b"exit 1", &sha256);
    no_build(&changed, Status::Unavailable, "do not match");
    // The record names the bytes at hand, never the claim about them.
    assert_eq!(changed.record.source_sha256, digest(b"exit 1"));

    let unknown = bench.build("b2", "exit 1");
    no_build(&unknown, Status::Unavailable, "not a reviewed fixture");

    let invalid = bench.build_as("b3", &[0xff], &digest(&[0xff]));
    no_build(&invalid, Status::Unavailable, "not UTF-8");

    let large = vec![b' '; 64 * 1024 + 1];
    let large = bench.build_as("b4", &large, &digest(&large));
    no_build(&large, Status::Unavailable, "too large");
    assert_eq!(bench.launches(), 0);
}

#[test]
fn stale_versions_and_changed_tools_are_refused_with_the_selection_recorded() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("b1", SOURCE);
    let current = bench.pins.clone();
    let launches = bench.launches();

    for stale in ["runner", "toolchain", "policy"] {
        bench.pins = current.clone();

        let pin = match stale {
            "runner" => &mut bench.pins.runner,
            "toolchain" => &mut bench.pins.toolchain,
            _ => &mut bench.pins.policy,
        };

        *pin = "earlier".into();
        let built = bench.build(&format!("b-{stale}"), SOURCE);
        no_build(&built, Status::Unavailable, stale);
        let ran = bench.run(&format!("r-{stale}"), &artifact, "{}");
        no_run(&ran, Status::Unavailable, stale);
        let selected = [
            &ran.record.runner,
            &ran.record.toolchain,
            &ran.record.policy,
        ];
        assert_eq!(selected.iter().filter(|pin| **pin == "earlier").count(), 1);
    }

    bench.pins = current;
    fs::write(bench.root.path().join("toolchain/std/fmt.a"), "other").unwrap();
    let built = bench.build("b2", SOURCE);
    no_build(&built, Status::Unavailable, "toolchain changed");
    assert_eq!(bench.launches(), launches);
}

#[test]
fn a_missing_control_refuses_its_own_phase() {
    let mut bench = Bench::new(&[SOURCE]);
    bench.runner.backend.missing.set(Some(Phase::Build));
    let built = bench.build("b1", SOURCE);
    no_build(&built, Status::Unavailable, "no control for Build");
    assert_eq!(bench.launches(), 0);

    bench.runner.backend.missing.set(Some(Phase::Run));
    let artifact = bench.artifact("b2", SOURCE);
    let ran = bench.run("r1", &artifact, "{}");
    no_run(&ran, Status::Unavailable, "no control for Run");
    assert_eq!(bench.launches(), 2);
}

#[test]
fn a_launcher_that_fails_is_not_mistaken_for_the_program() {
    let source = "echo plausible; echo 'cannot apply the policy' >&2; exit 0";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    bench.runner.backend.unlaunched.set(true);
    let ran = bench.run("r1", &artifact, "{}");
    no_run(&ran, Status::Unavailable, "cannot apply the policy");
    assert_eq!(ran.record.stdout, b"");
    let built = bench.build("b2", source);
    no_build(&built, Status::Unavailable, "before the program: exit 0");
}

#[test]
fn cancellation_and_expiry_before_dispatch_launch_nothing() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("b1", SOURCE);
    let (launches, deadline) = (bench.launches(), bench.deadline);

    bench.cancel.store(true, Ordering::Relaxed);
    no_build(&bench.build("b2", SOURCE), Status::Cancelled, "cancelled");
    no_run(
        &bench.run("r1", &artifact, "{}"),
        Status::Cancelled,
        "cancelled",
    );
    bench.cancel.store(false, Ordering::Relaxed);

    bench.deadline = Instant::now();
    no_build(&bench.build("b3", SOURCE), Status::Timeout, "deadline");
    no_run(
        &bench.run("r2", &artifact, "{}"),
        Status::Timeout,
        "deadline",
    );
    bench.deadline = deadline;
    assert_eq!(bench.launches(), launches);

    // Neither refusal costs the next attempt anything.
    let ran = bench.run("r3", &artifact, "{}");
    assert_eq!(ending(&ran.record), super::CLEAN);
}

#[test]
fn unenforceable_limits_are_refused() {
    let mut bench = Bench::new(&[SOURCE]);
    let usual = bench.limits;
    let cases = [
        (
            "one process",
            Limits {
                processes: at_least_one(2),
                ..usual
            },
        ),
        (
            "whole MiB",
            Limits {
                memory_bytes: NonZeroU64::MIN,
                ..usual
            },
        ),
    ];

    let most = |value| NonZeroU64::new(value + 1).unwrap();
    let [wall_ms, cpu_ms, memory_bytes, scratch_bytes] = CEILINGS.map(|(_, value)| most(value));
    let ceilings = [
        ("wall time", Limits { wall_ms, ..usual }),
        ("CPU time", Limits { cpu_ms, ..usual }),
        (
            "memory limit",
            Limits {
                memory_bytes,
                ..usual
            },
        ),
        (
            "scratch",
            Limits {
                scratch_bytes,
                ..usual
            },
        ),
    ];

    for (reason, limits) in cases.into_iter().chain(ceilings) {
        bench.limits = limits;
        no_build(&bench.build(reason, SOURCE), Status::Unavailable, reason);
    }

    assert_eq!(bench.launches(), 0);
}

#[test]
fn an_attempt_id_is_spent_once() {
    let mut bench = Bench::new(&[SOURCE]);
    let artifact = bench.artifact("a1", SOURCE);
    let launches = bench.launches();
    no_run(
        &bench.run("a1", &artifact, "{}"),
        Status::Unavailable,
        "attempt ID",
    );
    no_run(
        &bench.run("", &artifact, "{}"),
        Status::Unavailable,
        "attempt ID",
    );
    assert_eq!(bench.launches(), launches);
}

#[test]
fn only_the_named_build_and_its_exact_bytes_can_run() {
    let other = "exit 3";
    let mut bench = Bench::new(&[SOURCE, other]);
    let first = bench.artifact("b1", SOURCE);
    let same = bench.artifact("b2", SOURCE);
    let second = bench.artifact("b3", other);
    let launches = bench.launches();

    // Identical bytes from another build are still another build.
    assert_eq!(first.sha256, same.sha256);
    let ran = bench.run_as("r1", &same, "{}", |claims| claims.build = "b1".into());
    no_run(&ran, Status::Unavailable, "another build");
    let sha256 = first.sha256.clone();
    let ran = bench.run_as("r2", &second, "{}", |claims| {
        claims.artifact_sha256 = sha256
    });
    no_run(&ran, Status::Unavailable, "another build");
    let ran = bench.run_as("r3", &first, "{}", |claims| {
        claims.input_sha256 = digest(b"[]")
    });
    no_run(&ran, Status::Unavailable, "input bytes do not match");

    let mut stranger = Bench::new(&[SOURCE]);
    let foreign = stranger.artifact("b1", SOURCE);
    let ran = bench.run("r4", &foreign, "{}");
    no_run(&ran, Status::Unavailable, "another runner");

    let path = first.path();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&path, "echo changed").unwrap();
    let ran = bench.run("r5", &first, "{}");
    no_run(&ran, Status::Unavailable, "artifact changed");
    fs::remove_file(&path).unwrap();
    let ran = bench.run("r6", &first, "{}");
    no_run(&ran, Status::Unavailable, "artifact changed");
    assert_eq!(bench.launches(), launches);
}
