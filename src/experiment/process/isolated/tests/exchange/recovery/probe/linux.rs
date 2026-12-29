//! A disposable Linux subreaper owns the boundary independently of the
//! SQLite writer. Only observe may enter namespaces or start a workload.

pub(super) mod boundary;
pub(super) use crate::experiment::process::go::linux::host;
mod measure;
pub(super) mod process;
mod progress;
mod tests;
pub(super) mod watchdog;

use std::os::unix::fs::MetadataExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{child_subreaper, getpid, set_child_subreaper};

use super::*;
use crate::experiment::process::isolated::toolchain::file_sha256;
use progress::Log;
use watchdog::{Action, Point, Surface, Watch, Watchdog};

const GUARD: &str = "experiment::process::isolated::tests::exchange::recovery::probe::linux::guard";
type Observed<T = ()> = std::result::Result<T, Stage>;

pub(super) fn preflight() -> Readings {
    host::inspect().0
}

pub(super) fn observe(dir: &Path) -> io::Result<Report> {
    let mut nonce = [0; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut nonce)?;
    let plan = Plan {
        version: Version::V3,
        origin: Origin::Linux,
        observation_id: digest(&nonce),
        build: build()?,
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        arch: std::env::consts::ARCH.into(),
        policy: Policy::reviewed(),
        preflight: preflight(),
    };
    let mut report = Report::new(plan);
    report.validate()?;

    if !report.plan.preflight.missing().is_empty() {
        report.guard = GuardStatus::Stopped(Stage::Preflight);
        return Ok(report);
    }

    // Enter the namespaces before the multithreaded test harness starts.
    // The guard checks its actual executable against this plan again.
    let child = Command::new(host::UNSHARE)
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "--propagation",
            "private",
        ])
        .arg(std::env::current_exe()?)
        .args(["--exact", GUARD, "--ignored", "--nocapture"])
        .env_clear()
        .env("LOSS_GUARD", namespaces()?)
        .env("LOSS_PLAN", serde_json::to_string(&report.plan)?)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let saved = dir.join(progress::NAME);
    let exit = child.ok().and_then(|s| s.code());

    if !saved.try_exists()? {
        report.guard = GuardStatus::Stopped(Stage::Namespaces);
        return Ok(report);
    }

    let mut observed: Report = serde_json::from_slice(&read(&saved)?)?;
    observed.validate()?;

    if observed.plan != report.plan {
        return Err(io::Error::other("guard returned a different observation"));
    }

    observed.guard_exited(exit);
    Ok(observed)
}

pub(super) fn build() -> io::Result<Build> {
    Ok(Build {
        revision: env!("THO_BUILD_COMMIT").into(),
        rustc: env!("THO_BUILD_RUSTC").into(),
        executable_sha256: file_sha256(Path::new("/proc/self/exe"))?,
    })
}

pub(super) fn become_reaper() -> Observed {
    set_child_subreaper(Some(getpid())).map_err(|_| Stage::Subreaper)?;
    child_subreaper()
        .map_err(|_| Stage::Subreaper)?
        .ok_or(Stage::Subreaper)?;
    Ok(())
}

pub(super) fn namespaces() -> io::Result<String> {
    let user = fs::metadata("/proc/self/ns/user")?.ino();
    let mount = fs::metadata("/proc/self/ns/mnt")?.ino();
    Ok(format!("{user} {mount}"))
}

#[test]
#[ignore = "re-entered only by the Linux observer"]
fn guard() -> io::Result<()> {
    let Ok(parent) = std::env::var("LOSS_GUARD") else {
        return Ok(());
    };
    let here = namespaces()?;

    if parent.split_whitespace().count() != 2
        || parent
            .split_whitespace()
            .zip(here.split_whitespace())
            .any(|(a, b)| a == b)
        || !rustix::process::geteuid().is_root()
    {
        return Err(io::Error::other("missing private namespaces"));
    }

    let raw = std::env::var("LOSS_PLAN").map_err(io::Error::other)?;
    let plan: Plan = serde_json::from_str(&raw)?;

    if !admitted(&plan, &build()?) {
        return Err(io::Error::other("unverified guard plan"));
    }

    let mut report = Report::new(plan);
    progress::save(&report)?;
    let stopped = run(&mut report).err().unwrap_or(Stage::AwaitingGuardExit);
    report.guard = GuardStatus::Stopped(stopped);
    progress::save(&report)
}

fn admitted(plan: &Plan, running: &Build) -> bool {
    plan.version == Version::V3
        && plan.valid()
        && plan.origin == Origin::Linux
        && &plan.build == running
        && plan.preflight.missing().is_empty()
}

fn run(report: &mut Report) -> Observed {
    let (checks, parent) = host::inspect();
    let ready = checks.missing().is_empty();
    report.rechecked = Some(checks);
    let parent = parent.filter(|_| ready).ok_or(Stage::Preflight)?;
    become_reaper()?;

    progress::series(report, progress::save, |ticket, log| {
        let mut boundary = boundary::Boundary::new(&parent).map_err(|_| Stage::Controls)?;
        let result = boundary.arm(ticket.case, log).and_then(|()| {
            measure::run(
                &boundary,
                &boundary.root,
                Some(&boundary.leaf),
                ticket,
                log,
                process::Owner::output,
            )
        });

        finish(result, log, |log| boundary.dispose(log))
    })
}

fn finish(result: Observed, log: &Log, dispose: impl FnOnce(&Log) -> io::Result<()>) -> Observed {
    if matches!(
        result,
        Err(Stage::Reaping | Stage::Journal | Stage::FinalCounters)
    ) {
        return result;
    }

    // The private tree contains the only SQLite copy. Wait after reaping,
    // off the watchdog thread, until the evidence writer has synced the prefix.
    log.confirm_saved()?;
    dispose(log).map_err(|_| Stage::Disposal)?;
    result
}
