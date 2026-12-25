//! The boundary as reviewed data: the Seatbelt rules, the arguments and the
//! environment of the launcher, the resource limits and the ceilings. The
//! backend launches with exactly these values and the fingerprint is taken
//! from them, so changing one needs a new pin on both platforms before
//! anything can run.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use rustix::process::Resource;

use super::backend::Launch;
use super::supervise::TICK;
use super::toolchain::recipe;
use crate::experiment::bundle::digest;
use crate::experiment::execution::Phase;
use crate::experiment::execution::diagnostics::Control;

/// Applies the rules, then becomes the limiter.
pub(super) const LAUNCHER: &str = "/usr/bin/sandbox-exec";
/// Applies the memory limit, then becomes the program.
pub(super) const LIMITER: &str = "/usr/sbin/taskpolicy";

/// All a program finds in its environment. macOS checks the memory use of a few
/// processes at random and needs a call for it that the policy denies. Without
/// this switch about one launch in 700 would crash.
pub(super) const ENVIRONMENT: [(&str, &str); 1] = [("MallocProbGuard", "0")];

const NAME: &str = "macos-seatbelt-3";
const BUILD: &str = include_str!("seatbelt/build.sb");
const RUN: &str = include_str!("seatbelt/run.sb");
const KERNEL: &str = "kernel, Seatbelt policy";
const MIB: u64 = 1024 * 1024;

/// More than any reviewed phase needs: wall and CPU milliseconds, then bytes
/// of memory and scratch.
pub(super) const CEILINGS: [(&str, u64); 4] = [
    ("wall time", 300_000),
    ("CPU time", 600_000),
    ("memory", 4 << 30),
    ("scratch", 256 << 20),
];

/// Who holds a workload to each part of the boundary.
pub(super) fn controls() -> Vec<Control> {
    let sampled = format!("supervisor, every {} ms and at exit", TICK.as_millis());
    let scratch = format!("kernel, one writable file under RLIMIT_FSIZE, and {sampled}");
    [
        ("files", KERNEL),
        ("network", KERNEL),
        ("processes", KERNEL),
        ("exec", KERNEL),
        ("signals to others", KERNEL),
        ("names, arguments and environment of others", KERNEL),
        ("system calls", KERNEL),
        ("descriptors", "kernel, RLIMIT_NOFILE"),
        ("memory", "kernel, fatal limit on what the program maps"),
        ("scratch", &scratch),
        ("cpu", &sampled),
        ("wall", &sampled),
        ("output", "supervisor, bounded capture"),
    ]
    .map(|(name, enforced_by)| Control {
        name: name.into(),
        enforced_by: enforced_by.into(),
    })
    .into()
}

pub(super) fn profile(phase: Phase) -> &'static str {
    match phase {
        Phase::Build => BUILD,
        Phase::Run => RUN,
    }
}

/// Everything the launcher is given. `program` is the one path that may be
/// started and `name` is how the limiter finds it.
pub(super) fn arguments(launch: &Launch<'_>, program: &Path, name: &OsStr) -> Vec<OsString> {
    let mut paths = vec![
        ("PROGRAM", program),
        ("PHASE", launch.dir),
        ("WRITABLE", launch.writable),
    ];
    paths.extend(launch.library.map(|library| ("STD", library)));

    let mut arguments = Vec::new();

    for (parameter, path) in paths {
        let mut value = OsString::from(parameter);
        value.push("=");
        value.push(path);
        arguments.extend(["-D".into(), value]);
    }

    let memory = (launch.memory_bytes / MIB).to_string();
    arguments.extend(["-p", profile(launch.phase), LIMITER, "-m", &memory].map(OsString::from));
    arguments.push(name.into());
    arguments.extend(launch.args.iter().cloned());
    arguments
}

/// Limits the kernel applies to the process itself. `RLIMIT_CPU` would add
/// nothing: it sends one signal, and Go programs ignore that one.
pub(super) fn resources(scratch: u64) -> [(Resource, u64); 3] {
    [
        (Resource::Fsize, scratch),
        (Resource::Core, 0),
        (Resource::Nofile, 256),
    ]
}

pub(super) fn identity() -> String {
    let mut text = format!("{LAUNCHER}\n{ENVIRONMENT:?}\n{}", recipe());

    for phase in [Phase::Build, Phase::Run] {
        let launch = Launch {
            phase,
            dir: Path::new("<phase>"),
            args: &[],
            writable: Path::new("<writable>"),
            library: (phase == Phase::Build).then_some(Path::new("<library>")),
            memory_bytes: 64 * MIB,
        };

        for argument in arguments(&launch, Path::new("<program>"), OsStr::new("<name>")) {
            text.push_str(&format!("{}\n", argument.to_string_lossy()));
        }
    }

    for (resource, value) in resources(4096) {
        text.push_str(&format!("{resource:?}: {value}\n"));
    }

    for control in controls() {
        text.push_str(&format!("{}: {}\n", control.name, control.enforced_by));
    }

    for (name, most) in CEILINGS {
        text.push_str(&format!("{name}: at most {most}\n"));
    }

    format!("{NAME}+sha256.{}", digest(text.as_bytes()))
}
