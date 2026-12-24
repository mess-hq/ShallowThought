//! The boundary as reviewed text. Both platforms check it against its pin, so
//! a changed rule or build flag needs a new pin before anything can run.

use super::evidence::Control;
use super::record::Phase;
use super::toolchain::recipe;
use crate::experiment::bundle::digest;

const NAME: &str = "macos-seatbelt-1";
const BUILD: &str = include_str!("seatbelt/build.sb");
const RUN: &str = include_str!("seatbelt/run.sb");
const LAUNCHER: &str = "sandbox-exec -p <profile> taskpolicy -m <MiB> ./program";

const KERNEL: &str = "kernel, Seatbelt policy";
const SUPERVISOR: &str = "supervisor, sampled every 5 ms and at exit";

/// More than any reviewed phase needs: wall and CPU milliseconds, then bytes
/// of memory and scratch.
pub(super) const CEILINGS: [(&str, u64); 4] = [
    ("wall time", 300_000),
    ("CPU time", 600_000),
    ("memory", 4 << 30),
    ("scratch", 256 << 20),
];

pub(super) const CONTROLS: &[Control] = &[
    control("files", KERNEL),
    control("network", KERNEL),
    control("processes", KERNEL),
    control("exec", KERNEL),
    control("signals to others", KERNEL),
    control("memory", "kernel, fatal footprint limit"),
    control("scratch", "kernel, one writable file under RLIMIT_FSIZE"),
    control("cpu", SUPERVISOR),
    control("wall", SUPERVISOR),
    control("output", "supervisor, bounded capture"),
];

pub(super) fn profile(phase: Phase) -> &'static str {
    match phase {
        Phase::Build => BUILD,
        Phase::Run => RUN,
    }
}

pub(super) fn identity() -> String {
    let mut text = format!("{LAUNCHER}\n{}", recipe());

    for profile in [BUILD, RUN] {
        text.push_str(profile);
    }

    for control in CONTROLS {
        text.push_str(&format!("{}: {}\n", control.name, control.enforced_by));
    }

    for (name, most) in CEILINGS {
        text.push_str(&format!("{name}: at most {most}\n"));
    }

    format!("{NAME}+sha256.{}", digest(text.as_bytes()))
}

const fn control(name: &'static str, enforced_by: &'static str) -> Control {
    Control { name, enforced_by }
}
