//! A disposable subreaper in its own user and mount namespaces owns every
//! resource except the SQLite writer. No saved group number authorizes a kill.

mod boundary;
mod process;

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{getpid, set_child_subreaper};

use super::*;
use boundary::Boundary;

const GUARD: &str = "experiment::process::isolated::tests::exchange::recovery::probe::linux::guard";

pub(super) fn observe(dir: &Path) -> io::Result<Report> {
    let mut report = host()?;

    if report.policy.fixture_sha256 != FIXTURE_SHA {
        report.stopped_at = Some(Stage::Fixture);
        return Ok(report);
    }

    if let Err(stage) = boundary::delegation(&report) {
        report.stopped_at = Some(stage);
        return Ok(report);
    }

    // unshare must run before the multithreaded test harness starts. Only
    // this copy sees the scratch mount. Ask for no privileges on the host.
    let child = Command::new("/usr/bin/unshare")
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
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let saved = dir.join("guard.json");

    if !child.is_ok_and(|s| s.success()) || !saved.try_exists()? {
        report.stopped_at = Some(if dir.join("armed").try_exists()? {
            Stage::InterruptedGuard
        } else {
            Stage::Namespaces
        });
        return Ok(report);
    }

    report = serde_json::from_slice(&read(&saved)?)?;
    fs::remove_file(saved)?;
    fs::remove_file(dir.join("armed"))?;

    Ok(report)
}

fn host() -> io::Result<Report> {
    let (cgroup_v2, read_only) = boundary::mount_status();
    Ok(Report {
        cgroup_v2,
        read_only,
        policy: Policy::reviewed(),
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        arch: std::env::consts::ARCH.into(),
        stopped_at: None,
        rows: vec![],
    })
}

fn namespaces() -> io::Result<String> {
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

    let mut report = host()?;
    fs::File::create_new("armed")?.sync_all()?;
    report.stopped_at = run(&mut report).err();
    fs::write("guard.json", serde_json::to_vec(&report)?)?;
    Ok(())
}

fn run(report: &mut Report) -> std::result::Result<(), Stage> {
    if report.policy.fixture_sha256 != FIXTURE_SHA {
        return Err(Stage::Fixture);
    }

    let parent = boundary::delegation(report)?;
    set_child_subreaper(Some(getpid())).map_err(|_| Stage::Subreaper)?;

    for (side, load) in CASES {
        let mut row = Row {
            side,
            load,
            data: Observations::default(),
        };
        let status = attempt(&parent, &mut row);
        let stop = row.problem().is_some();
        report.rows.push(row);
        status?;

        if stop {
            break;
        }
    }

    Ok(())
}

fn attempt(parent: &Path, row: &mut Row) -> std::result::Result<(), Stage> {
    let mut boundary = Boundary::new(parent).map_err(|_| Stage::Controls)?;
    let result = boundary
        .arm(&mut row.data)
        .and_then(|()| measure(&boundary, row));

    if matches!(result, Err(Stage::Reaping)) {
        return result;
    }

    // Don't remove a possibly live workload's tree. An early failure before
    // dispatch still has to account for every resource already created.
    boundary
        .dispose(&mut row.data)
        .map_err(|_| Stage::Disposal)?;
    result
}

fn measure(boundary: &Boundary, row: &mut Row) -> std::result::Result<(), Stage> {
    let start = Instant::now();
    let data = &mut row.data;
    let mut owner = process::Owner::spawn(&boundary.root, Some(&boundary.leaf), row.side, row.load)
        .map_err(|_| Stage::Dispatch)?;
    let live = std::thread::scope(|scope| {
        // This independent timer also runs while the owner is stuck in a
        // checkpoint. Nothing leaves the launch gate until it is armed.
        let (cancel, stop) = std::sync::mpsc::channel();
        let (armed, ready) = std::sync::mpsc::channel();
        let timer = scope.spawn(|| boundary.watch(start, armed, stop));
        let live = ready
            .recv()
            .map_err(|_| Stage::Watchdog)
            .and_then(|()| interrupt(boundary, start, &mut owner, data));
        let _ = owner.stop();

        if live.is_err() {
            let _ = cancel.send(());
        }

        let result = timer.join().unwrap();
        data.trigger = result.0;
        data.kill_sent = result.1;
        live
    });

    process::reap(data).map_err(|_| Stage::Reaping)?;
    data.end = Some(boundary.sample(start).map_err(|_| Stage::FinalCounters)?);
    live?;

    if !data.kill_sent || data.trigger.is_none() {
        return Err(Stage::Watchdog);
    }

    process::inspect(&boundary.root, data).map_err(|_| Stage::Journal)
}

fn interrupt(
    boundary: &Boundary,
    start: Instant,
    owner: &mut process::Owner,
    data: &mut Observations,
) -> std::result::Result<(), Stage> {
    let pid = owner.launch().map_err(|_| Stage::Dispatch)?;
    boundary.verify(pid).map_err(|_| Stage::Membership)?;
    data.witnessed_group = Some(pid);

    if start.elapsed().as_micros() >= u128::from(STOP_WALL) {
        return Err(Stage::Watchdog);
    }

    owner.ready().map_err(|_| Stage::Checkpoint)?;
    data.before = Some(boundary.sample(start).map_err(|_| Stage::Checkpoint)?);
    data.owner_signal = owner.stop().map_err(|_| Stage::OwnerDeath)?;
    owner.survived().map_err(|_| Stage::Survivor)?;
    data.after = Some(boundary.sample(start).map_err(|_| Stage::Survivor)?);
    Ok(())
}

#[test]
fn both_barriers_survive_real_owner_loss_with_a_pipe_double() {
    // PR_SET_CHILD_SUBREAPER and wait(-1) must never affect other tests.
    let test =
        "experiment::process::isolated::tests::exchange::recovery::probe::linux::double_guard";
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env_clear()
        .env("LOSS_REGRESSION", "1")
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
}

#[test]
#[ignore = "dedicated subreaper for pipe doubles only"]
fn double_guard() {
    if std::env::var_os("LOSS_REGRESSION").is_none() {
        return;
    }

    set_child_subreaper(Some(getpid())).unwrap();

    for side in [Side::Before, Side::After] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut owner = process::Owner::spawn(dir, None, side, Load::Idle).unwrap();
        let pid = owner.launch().unwrap();
        owner.ready().unwrap();
        assert!(matches!(Snapshot::inspect(dir), Err(Error::Held)));
        assert_eq!(owner.stop().unwrap(), Some(libc::SIGKILL));
        owner.survived().unwrap();
        let mut data = Observations::default();
        process::reap(&mut data).unwrap();
        assert_eq!(data.reaped, [(pid, None)]);
        assert!(data.no_children);
        let journal = fs::read(dir.join(journal::NAME)).unwrap();

        let groups = if side == Side::After {
            vec![pid]
        } else {
            vec![]
        };

        for _ in 0..2 {
            process::inspect(dir, &mut data).unwrap();
            assert_eq!(data.journal_groups.as_ref(), Some(&groups));
            assert!(data.held_without_receipt);
            let mut writer = Writer::open(dir).unwrap();
            assert!(matches!(
                writer.checkpoint(1, Fact::Started(pid)),
                Err(Error::Lost)
            ));
            assert!(matches!(
                writer.claim(String::new(), vec![], 0),
                Err(Error::Held)
            ));
        }

        assert_eq!(fs::read(dir.join(journal::NAME)).unwrap(), journal);
        root.close().unwrap();
    }
}
