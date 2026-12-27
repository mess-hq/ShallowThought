//! The journal owner is also the actual parent. A separate pipe connects
//! the fixture to its owner. Only SIGKILL at the barrier should close it.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Child;

use rustix::io::Errno;
use rustix::process::{WaitOptions, wait};

use super::*;
use crate::experiment::execution::Mode;

const OWNER: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::linux::process::owner";
const PRESSURE: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::fixture::pressure";
const DOUBLE: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::linux::process::stand_in";

pub(super) struct Owner {
    child: Child,
    pipe: UnixStream,
}

impl Owner {
    pub fn spawn(dir: &Path, leaf: Option<&Path>, side: Side, load: Load) -> io::Result<Self> {
        journal::create(dir).map_err(io::Error::other)?;
        let (pipe, peer) = UnixStream::pair()?;
        pipe.set_read_timeout(Some(Duration::from_secs(5)))?;
        pipe.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut command = helper(OWNER)?;

        if let Some(leaf) = leaf {
            command.env("LOSS_LEAF", leaf);
        }

        let child = command
            .current_dir(dir)
            .env("LOSS_SIDE", format!("{side:?}"))
            .env("LOSS_LOAD", format!("{load:?}"))
            .stdin(Stdio::from(OwnedFd::from(peer.try_clone()?)))
            .stderr(Stdio::from(OwnedFd::from(peer)))
            .spawn()?;
        Ok(Self { child, pipe })
    }

    pub fn launch(&mut self) -> io::Result<i32> {
        self.pipe.write_all(b"L")?;
        expect(&mut self.pipe, b'P')?;
        let mut pid = [0; 4];
        self.pipe.read_exact(&mut pid)?;
        let pid = i32::from_le_bytes(pid);

        if pid <= 0 {
            return Err(io::Error::other("bad group"));
        }

        Ok(pid)
    }

    pub fn ready(&mut self) -> io::Result<()> {
        self.pipe.write_all(b"+")?;
        expect(&mut self.pipe, b'R')?;
        self.pipe.write_all(b"C")?;
        expect(&mut self.pipe, b'B')
    }

    pub fn stop(&mut self) -> io::Result<Option<i32>> {
        if self.child.try_wait()?.is_none() {
            self.child.kill()?;
        }

        Ok(self.child.wait()?.signal())
    }

    pub fn survived(&mut self) -> io::Result<()> {
        expect(&mut self.pipe, b'S')
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn helper(test: &str) -> io::Result<Command> {
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(["--exact", test, "--ignored", "--nocapture"])
        .env_clear()
        .stdout(Stdio::null());
    Ok(cmd)
}

fn expect(input: &mut impl Read, expected: u8) -> io::Result<()> {
    let mut byte = [0];
    input.read_exact(&mut byte)?;

    if byte != [expected] {
        return Err(io::Error::other("unexpected barrier"));
    }

    Ok(())
}

#[test]
#[ignore = "disposable journal owner"]
fn owner() -> Result<()> {
    let Ok(side) = std::env::var("LOSS_SIDE") else {
        return Ok(());
    };
    let dir = std::env::current_dir()?;
    let mut writer = Writer::open(&dir)?;
    let mut control = io::stdin().lock();
    let mut witness = io::stderr().lock();
    let leaf = std::env::var_os("LOSS_LEAF");
    let load = std::env::var("LOSS_LOAD").map_err(|_| Error::Lost)?;
    expect(&mut control, b'L')?;

    let source = if leaf.is_some() {
        FIXTURE
    } else {
        "pipe double"
    };

    let manifest = manifest(source, &side, &load)?;
    let owner = writer.claim(
        manifest,
        b"scratch".to_vec(),
        now_ms().map_err(|_| Error::Lost)? + WALL_US / 1000,
    )?;
    writer.checkpoint(owner, Fact::Dispatch("probe-build".into()))?;

    let mut command = match leaf {
        Some(leaf) => confined(Path::new(&leaf), &load)?,
        None => {
            let mut cmd = helper(DOUBLE)?;
            cmd.env("LOSS_DOUBLE", "1");
            cmd
        }
    };

    let mut child = command
        .process_group(0)
        .stdin(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    witness.write_all(b"P")?;
    witness.write_all(&(child.id() as i32).to_le_bytes())?;
    expect(&mut control, b'+')?;
    child.stdin.as_mut().ok_or(Error::Lost)?.write_all(b"+")?;
    expect(&mut control, b'C')?;

    if side == "After" {
        writer.checkpoint(owner, Fact::Started(child.id() as i32))?;
    }

    witness.write_all(b"B")?;
    // Keep the write end and the writer live. Never authorize a receipt.
    let _ = control.read(&mut [0]);
    drop(child.stdin.take());
    let _ = child.wait();
    Err(Error::Lost)
}

fn manifest(source: &str, side: &str, load: &str) -> Result<String> {
    // Reuse the reservation and dispatch protocol, never the runner. There
    // will be no build result and no control can be judged from this probe.
    let limits = Limits {
        wall_ms: (WALL_US / 1000).try_into().unwrap(),
        cpu_ms: (CPU_US / 1000).try_into().unwrap(),
        memory_bytes: MEMORY.try_into().unwrap(),
        scratch_bytes: SCRATCH.try_into().unwrap(),
        processes: std::num::NonZeroU64::MIN,
        stdout_bytes: 4096_u64.try_into().unwrap(),
        stderr_bytes: 4096_u64.try_into().unwrap(),
    };
    let pins = controls::Pins {
        mode: Mode::Simulated,
        runner: "owner-loss-v1".into(),
        toolchain: "rust-test".into(),
        policy: format!("{side}-{load}"),
        build: limits,
        run: limits,
    };
    let evidence = freeze(&CONTROLS, pins.clone(), ("probe", source), "probe")?;
    Ok(evidence.frozen(&pins, source)?)
}

fn confined(leaf: &Path, load: &str) -> io::Result<Command> {
    let mut command = helper(PRESSURE)?;
    let procs = fs::OpenOptions::new()
        .write(true)
        .open(leaf.join("cgroup.procs"))?;
    command.current_dir("scratch").env("LOSS_PRESSURE", load);

    // SAFETY: the child writes a static byte to an already open descriptor
    // and returns a raw OS error on failure. No locks, allocation or unwind.
    // The kernel moves the calling process before exec can run fixture code.
    unsafe {
        command.pre_exec(move || match rustix::io::write(&procs, b"0") {
            Ok(1) => Ok(()),
            Ok(_) => Err(io::Error::from_raw_os_error(libc::EIO)),
            Err(e) => Err(e.into()),
        })
    };

    Ok(command)
}

pub(super) fn inspect(dir: &Path, data: &mut Observations) -> Result<()> {
    let snapshot = Snapshot::inspect(dir)?;
    let check = snapshot.current().ok_or(Error::Damaged)?;

    if snapshot.damaged || snapshot.history.checks.len() != 1 || check.groups.len() != 1 {
        return Err(Error::Damaged);
    }

    data.journal_groups = Some(check.groups[0].clone());
    data.held_without_receipt = check.held()
        && check.unresolved() == Some("probe-build")
        && check.records.is_empty()
        && check.bundle.is_none()
        && check.cleanup.is_none();
    Ok(())
}

// Only in a dedicated subreaper. Account even for descendants that the
// owner didn't have time to identify. Never signal a saved PID or PGID.
pub(super) fn reap(data: &mut Observations) -> io::Result<()> {
    let start = Instant::now();

    while start.elapsed() < Duration::from_secs(6) {
        match wait(WaitOptions::NOHANG) {
            Ok(Some((pid, status))) => data
                .reaped
                .push((pid.as_raw_nonzero().get(), status.terminating_signal())),
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(Errno::INTR) => continue,
            Err(Errno::CHILD) => {
                data.no_children = true;
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
    }

    Err(io::Error::other("unconfirmed reaping"))
}

#[test]
#[ignore = "pipe-only child for the ordinary regression"]
fn stand_in() -> io::Result<()> {
    if std::env::var_os("LOSS_DOUBLE").is_none() {
        return Ok(());
    }

    let mut input = io::stdin().lock();
    expect(&mut input, b'+')?;
    io::stderr().write_all(b"R")?;
    assert_eq!(input.read(&mut [0])?, 0);
    io::stderr().write_all(b"S")
}
