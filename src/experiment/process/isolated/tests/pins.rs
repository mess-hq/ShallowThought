//! The reviewed list. A changed fixture, policy, build flag or runner fails
//! here on both platforms before anybody can launch it.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::super::admission::{Pins, RUNNER};
use super::super::backend::{Backend, Missing};
use super::super::runner::Runner;
use super::super::toolchain::Toolchain;
use super::super::{BuildRequest, Control, policy};
use super::double::Bench;
use super::{ending, limits};
use crate::experiment::bundle::digest;
use crate::experiment::execution::{Cleanup, Mode, Phase, Status};

pub(super) const TRIAL: &str =
    include_str!("../../../../../examples/isolated-runner/fixtures/trial.go");
pub(super) const LIMITS: &str =
    include_str!("../../../../../examples/isolated-runner/fixtures/limits.go");
pub(super) const BOUNDARY: &str =
    include_str!("../../../../../examples/isolated-runner/fixtures/boundary.go");
pub(super) const BROKEN: &str =
    include_str!("../../../../../examples/isolated-runner/fixtures/broken.go");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Reviewed {
    pub pins: Pins,
    pub fixtures: BTreeMap<String, String>,
}

pub(super) fn reviewed() -> Reviewed {
    let text = include_str!("../../../../../examples/isolated-runner/pins.json");
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_reviewed_pins_name_these_exact_bytes() {
    let reviewed = reviewed();
    let fixtures = [
        ("trial.go", TRIAL),
        ("limits.go", LIMITS),
        ("boundary.go", BOUNDARY),
        ("broken.go", BROKEN),
    ];
    let actual: BTreeMap<_, _> = fixtures
        .into_iter()
        .map(|(name, source)| (name.to_owned(), digest(source.as_bytes())))
        .collect();
    assert_eq!(reviewed.fixtures, actual);
    assert_eq!(reviewed.pins.policy, policy::identity());
    assert_eq!(reviewed.pins.runner, RUNNER);
}

#[test]
fn both_policies_deny_by_default_and_differ_in_the_library_alone() {
    let [build, run] = [Phase::Build, Phase::Run].map(policy::profile);

    // The first denial does not reach these on its own.
    for family in [
        "process-info*",
        "syscall-unix",
        "system-fcntl",
        "syscall-mach",
        "syscall-mig",
    ] {
        let rule = format!("\n(deny {family})\n");
        assert!(run.contains(&rule), "{family}");
    }

    // Memory hidden by any of these would escape its limit.
    for call in ["protect", "madvise", "memory_entry", "remap", "purgable"] {
        let mut rules = build.lines().filter(|line| !line.starts_with(';'));
        assert!(!rules.any(|rule| rule.contains(call)), "{call}");
    }

    let extra = build.strip_prefix(run).unwrap();
    assert!(run.starts_with("(version 1)\n(deny default)\n"));
    assert!(!run.contains("STD") && !run.contains("(allow default)"));
    let rules: Vec<_> = extra.lines().filter(|l| !l.starts_with(';')).collect();
    assert_eq!(rules, [r#"(allow file-read* (subpath (param "STD")))"#]);
}

#[test]
fn a_host_without_a_backend_says_what_is_missing() {
    let bench = Bench::new(&[]);
    let toolchain = Toolchain::open(&bench.root.path().join("toolchain")).unwrap();
    let sha256 = digest(TRIAL.as_bytes());
    let allowed = [sha256.clone()].into();
    let mut runner = Runner::new(Missing, toolchain, allowed, bench.root.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let built = runner.build(
        &BuildRequest {
            attempt: "b1",
            source: TRIAL.as_bytes(),
            source_sha256: &sha256,
            pins: &runner.installed(),
            limits: limits(),
        },
        &Control {
            cancel: &cancel,
            deadline: Instant::now() + Duration::from_secs(60),
        },
    );
    let built = built.unwrap();
    let refused = (Status::Unavailable, None, Cleanup::NotStarted);
    assert_eq!(ending(&built.record), refused);
    assert_eq!(built.record.mode, Mode::Isolated);
    assert_eq!(built.record.policy, Missing.policy());
    assert!(built.artifact.is_none());
    let reason = built.evidence.reason.unwrap();
    assert!(reason.contains("isolation is unavailable"), "{reason}");
}
