//! The observer is the sole SQLite owner. The subreaper owns the children,
//! the live cgroup descriptors and the gates. Losing either is terminal.

use crate::experiment::process::go::linux::{launch, timer};
mod measure;
mod stage;
mod tests;

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::time::Duration;

use super::super::linux::{self as probe, boundary::Boundary, host};
use super::*;
pub(super) use stage::prepare;

const GUARD: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::go::linux::guard";

pub(super) fn preflight(lab: Option<&Path>, pin: Option<&str>, fixture: Fixture) -> Result<String> {
    let (checks, _) = capabilities();
    let policy = hash(&fixture.policy())?;
    println!("Read-only preflight · 0 workload starts · policy SHA-256 {policy}");

    for reason in checks.missing() {
        println!("BLOCKED · {reason}");
    }

    if std::env::consts::ARCH != "aarch64" || rustix::process::geteuid().is_root() {
        println!("BLOCKED · ordinary Linux ARM64 user required");
        return Err(Error::Lost);
    }

    if rustix::param::page_size() as u64 != PAGE {
        println!("BLOCKED · private run scratch requires 4 KiB pages");
        return Err(Error::Lost);
    }

    let Some((lab, trusted)) = lab.zip(pin) else {
        println!("BLOCKED · no separately reviewed toolchain selection");
        return Err(Error::Lost);
    };

    let (selection, _, _) = stage::selected(lab, trusted, fixture).inspect_err(|_| {
        println!("BLOCKED · selection, toolchain or executable mismatch · 0 workload starts");
    })?;

    ensure(lab.parent() == std::env::var_os("HOME").as_deref().map(Path::new))?;

    if lab.join("result").try_exists()? || reservation(lab, &selection)?.try_exists()? {
        println!("HOLD · observation already reserved. Recover evidence only.");
        return Err(Error::Spent);
    }

    ensure(checks.missing().is_empty())?;
    Ok("Selected identities match. Setup and measured bounds remain unverified.\n".into())
}

fn namespaces() -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let network = fs::metadata("/proc/self/ns/net")?.ino();
    Ok(format!("{} {network}", probe::namespaces()?))
}

fn capabilities() -> (Readings, Option<PathBuf>) {
    let (mut checks, parent) = host::inspect();
    checks.leaf_interfaces &= host::membership().is_some_and(|leaf| {
        probe::boundary::counter(&leaf, "cpu.stat", "throttled_usec ").is_ok()
            && probe::boundary::counter(&leaf, "pids.events", "max ").is_ok()
    });
    checks.memory_headroom = parent
        .as_deref()
        .is_some_and(|p| host::enough(p, Policy::fixed().headroom));
    (checks, parent)
}

fn reservation(lab: &Path, selection: &Selection) -> Result<PathBuf> {
    let home = lab.parent().ok_or(Error::Lost)?;
    ensure(home.is_absolute() && valid_hash(&selection.observation))?;
    Ok(home.join(format!(".st-go-spent-{}", selection.observation)))
}

fn reserve(lab: &Path, plan: &Plan) -> Result<PathBuf> {
    plan.validate()?;
    let path = reservation(lab, &plan.selection)?;
    let mut slot = fs::File::create_new(&path)?;
    slot.write_all(&serde_json::to_vec(plan)?)?;
    slot.sync_all()?;
    fs::File::open(path.parent().ok_or(Error::Damaged)?)?.sync_all()?;
    let dir = lab.join("result");
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    fs::File::open(lab)?.sync_all()?;
    save(&dir, "plan.json", &serde_json::to_vec(plan)?)?;
    Ok(dir)
}

pub(super) fn observe(lab: &Path, trusted: &str, fixture: Fixture) -> Result<String> {
    preflight(Some(lab), Some(trusted), fixture)?;
    let (selection, candidate, _) = stage::selected(lab, trusted, fixture)?;
    let (preflight, _) = capabilities();
    ensure(!rustix::process::geteuid().is_root() && preflight.missing().is_empty())?;
    let plan = Plan {
        mode: Mode::ReviewedFixture,
        selection,
        candidate,
        preflight,
        approved_sha256: trusted.into(),
        deadline_ms: now_ms().map_err(|_| Error::Lost)? + Policy::fixed().outer_us / 1000,
    };
    let dir = reserve(lab, &plan).inspect_err(|_| {
        println!("HOLD · reservation refused. Preserve any existing result.");
    })?;
    observe_reserved(&dir, plan, trusted).inspect_err(|_| {
        println!("HOLD · preserve this reservation and its evidence · no retry");
    })
}

fn observe_reserved(dir: &Path, plan: Plan, trusted: &str) -> Result<String> {
    let (writer, owner) = claim(dir, &plan)?;
    save(
        dir,
        PROGRESS,
        &serde_json::to_vec(&Guard::new(plan.clone())?)?,
    )?;
    let (mut pipe, peer) = UnixStream::pair()?;
    let child = Command::new(host::UNSHARE)
        .args([
            "--user",
            "--map-root-user",
            "--mount",
            "--propagation",
            "private",
            "--net",
        ])
        .arg(std::env::current_exe()?)
        .args(["--exact", GUARD, "--ignored", "--nocapture"])
        .env_clear()
        .env("ST_GO_GUARD", namespaces()?)
        .env("ST_GO_APPROVED", trusted)
        .process_group(0)
        .current_dir(dir)
        .stdin(Stdio::from(OwnedFd::from(peer)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    let witness = match child {
        Ok(mut child) => {
            let protocol_complete = serve(&mut pipe, writer, owner).is_ok();
            drop(pipe);
            let status = child.wait()?;
            report::Witness {
                status: status
                    .code()
                    .map(Exit::Code)
                    .or_else(|| status.signal().map(Exit::Signal)),
                protocol_complete,
            }
        }
        Err(_) => {
            drop(writer);
            report::Witness {
                status: None,
                protocol_complete: false,
            }
        }
    };

    let report = Report::collect(dir, &plan, Some(witness))?;
    let bytes = serde_json::to_vec(&report)?;
    save(dir, FINAL, &bytes)?;
    let sha = digest(&bytes);
    let summary = report.summary()?;

    for _ in 0..2 {
        ensure(summary == replay_file(&read(&dir.join(FINAL))?, &sha)?)?;
    }

    println!("{summary}go-fixture.json · SHA-256 {sha}");
    ensure(summary.starts_with("DEMONSTRATED"))?;
    Ok(String::new())
}

fn serve(pipe: &mut UnixStream, mut writer: Writer, owner: i64) -> Result<()> {
    pipe.set_read_timeout(Some(Duration::from_micros(Policy::fixed().outer_us)))?;
    pipe.write_all(b"G")?;

    loop {
        let mut length = [0; 4];
        pipe.read_exact(&mut length)?;
        let length = u32::from_le_bytes(length);

        if length == 0 {
            return Ok(());
        }

        ensure(u64::from(length) <= MAX_FILE)?;
        let mut bytes = vec![0; length as usize];
        pipe.read_exact(&mut bytes)?;
        let fact: Fact = serde_json::from_slice(&bytes)?;
        ensure(!matches!(fact, Fact::ProbeCompleted(_)))?;
        writer.checkpoint(owner, fact)?;
        pipe.write_all(b"K")?;
    }
}

fn commit(pipe: &mut UnixStream, fact: Fact) -> Result<()> {
    let bytes = serde_json::to_vec(&fact)?;
    ensure(bytes.len() as u64 <= MAX_FILE)?;
    pipe.write_all(&(bytes.len() as u32).to_le_bytes())?;
    pipe.write_all(&bytes)?;
    expect(pipe, b'K')
}

fn expect(pipe: &mut UnixStream, expected: u8) -> Result<()> {
    let mut byte = [0];
    pipe.read_exact(&mut byte)?;
    ensure(byte == [expected])
}

#[test]
#[ignore = "private subreaper, entered only by the selected observer"]
fn guard() -> Result<()> {
    let Ok(parent) = std::env::var("ST_GO_GUARD") else {
        return Ok(());
    };
    let trusted = std::env::var("ST_GO_APPROVED").map_err(|_| Error::Lost)?;
    let here = namespaces()?;
    ensure(
        parent.split_whitespace().count() == 3
            && parent
                .split_whitespace()
                .zip(here.split_whitespace())
                .all(|(a, b)| a != b)
            && rustix::process::geteuid().is_root(),
    )?;
    let mut pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    pipe.set_read_timeout(Some(Duration::from_micros(Policy::fixed().outer_us)))?;
    expect(&mut pipe, b'G')?;
    let dir = std::env::current_dir()?;
    let plan: Plan = serde_json::from_slice(&read(&dir.join("plan.json"))?)?;
    let lab = dir.parent().ok_or(Error::Lost)?;
    let (selection, candidate, tools) = stage::selected(lab, &trusted, plan.fixture())?;
    let (checks, parent) = capabilities();
    ensure(
        plan.mode == Mode::ReviewedFixture
            && read(&reservation(lab, &selection)?)? == serde_json::to_vec(&plan)?
            && plan.selection == selection
            && plan.approved_sha256 == trusted
            && plan.candidate == candidate
            && plan.preflight == checks,
    )?;
    plan.validate()?;
    let parent = parent.ok_or(Error::Lost)?;
    let cancel = Arc::new(AtomicBool::new(false));

    for sig in [libc::SIGINT, libc::SIGTERM] {
        signal_hook::flag::register(sig, cancel.clone())?;
    }

    // There is no guard restart, even with a still-valid plan and a new
    // socket. Keep this admission marker alongside the original journal.
    let admitted = fs::File::create_new(dir.join("guard-admitted"))?;
    admitted.sync_all()?;
    fs::File::open(&dir)?.sync_all()?;
    probe::become_reaper().map_err(|_| Error::Lost)?;
    let owner = pipe.try_clone()?;
    let mut checkpoint = |fact| commit(&mut pipe, fact);
    let mut persist = |guard: &Guard| save(&dir, PROGRESS, &serde_json::to_vec(guard)?);
    let start = Instant::now();
    let remaining = plan
        .deadline_ms
        .saturating_sub(now_ms().map_err(|_| Error::Lost)?);
    ensure(remaining > 0)?;
    let spent = plan
        .candidate
        .policy
        .outer_us
        .saturating_sub(remaining.saturating_mul(1000));
    let start = start
        .checked_sub(Duration::from_micros(spent))
        .ok_or(Error::Lost)?;
    let mut host = Host::new(&dir, plan, &mut checkpoint, &mut persist)?;
    let lab = measure::Lab {
        parent: &parent,
        owner: &owner,
        tools: &tools,
        cancel: &cancel,
        start,
    };
    host.run(|trial, input, phase| lab.attempt(trial, input, phase))?;
    pipe.write_all(&0u32.to_le_bytes())?;
    Ok(())
}

#[test]
fn a_fresh_lab_cannot_reserve_a_spent_observation() {
    let home = tempfile::tempdir().unwrap();
    let a = tempfile::tempdir_in(home.path()).unwrap();
    let b = tempfile::tempdir_in(home.path()).unwrap();
    let plan = exercise::plan(b"one observation");
    let dir = reserve(a.path(), &plan).unwrap();
    let marker = reservation(a.path(), &plan.selection).unwrap();
    let bytes = fs::read(&marker).unwrap();
    assert_eq!(bytes, fs::read(dir.join("plan.json")).unwrap());
    assert!(reserve(a.path(), &plan).is_err());
    assert!(reserve(b.path(), &plan).is_err());
    // A different fixture cannot use the old observation ID either.
    let output = exercise::selected(b"one observation", Fixture::Output);
    assert!(reserve(b.path(), &output).is_err());
    assert!(!b.path().join("result").exists());
    assert_eq!(bytes, fs::read(&marker).unwrap());
    let fresh = exercise::selected(b"fresh stdout observation", Fixture::Output);
    assert!(reserve(b.path(), &fresh).is_ok());
    assert!(reserve(b.path(), &fresh).is_err());
}

use crate::experiment::process::go::Error as GuardError;

impl launch::Progress for Host<'_> {
    fn row(&mut self) -> std::result::Result<&mut Row, GuardError> {
        Host::row(self).map_err(|_| GuardError::Damaged)
    }

    fn started(&mut self) -> std::result::Result<(), GuardError> {
        Host::started(self).map_err(|_| GuardError::Lost)
    }

    fn persist(&mut self) -> std::result::Result<(), GuardError> {
        Host::persist(self).map_err(|e| match e {
            Error::Interrupted => GuardError::Interrupted,
            _ => GuardError::Held,
        })
    }

    fn trace(&self) -> Trace {
        self.guard.plan.fixture().into()
    }
}
