//! Synchronize on actual writes and waitid, never on elapsed time. The
//! two helpers run only this Rust test image, outside any guest or cgroup.

use super::*;
use rustix::process::Pid;

const WRITER: &str = concat!(module_path!(), "::writer");
const CHUNK: usize = 256;

#[test]
fn real_gate_distinguishes_a_live_stop_from_a_natural_exit() -> Result<()> {
    let live = run(true)?;
    let exited = run(false)?;
    assert_eq!(live.last_exit(), Some(Exit::Signal(libc::SIGKILL)));
    assert!(live.output_request.as_ref().is_some_and(|r| r.sent));
    assert!(live.kill_sent.is_none() && live.intervention.is_none());
    assert_eq!(live.steps[0].capture, Some(Capture::BeforeReap));
    assert_eq!(exited.last_exit(), Some(Exit::Code(0)));
    assert!(exited.output_request.is_none());
    assert!(exited.kill_sent.is_none() && exited.intervention.is_none());
    assert_eq!(exited.steps[0].capture, Some(Capture::FinalDrain));

    for row in [live, exited] {
        let step = &row.steps[0];
        assert!(step.started && step.executed_sha256.as_ref() == Some(&step.staged_sha256));
        assert_eq!(step.stdout, [HOLDS, &[b' '; 4026]].concat());
        assert_eq!(step.stderr, SCRATCH);
        assert!(step.truncated && row.stop == Some(Stop::Output));
        assert_eq!((step.stdout_discarded, step.stderr_discarded), (1, 0));
        let pid = Pid::from_raw(step.spawned.unwrap()).unwrap();
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        assert!(matches!(
            waitid(WaitId::Pid(pid), options),
            Err(rustix::io::Errno::CHILD)
        ));
    }

    Ok(())
}

fn run(live: bool) -> Result<Row> {
    let dir = tempfile::tempdir()?;
    let plan = exercise::selected(b"raw pipes", Fixture::Output);
    let budget = Budget::new(&plan.candidate.policy, 2, 0);
    let leaf = FakeLeaf::new(Cut::Output);
    let (owner, _peer) = UnixStream::pair()?;
    let sends = AtomicUsize::new(0);
    let clock = Timer {
        surface: &leaf,
        owner: &owner,
        cancel: &AtomicBool::new(false),
        start: Instant::now(),
        budget,
        tick: Duration::from_millis(5),
        gate_sends: Some(&sends),
    };
    let mut streams = Streams::new(&budget.limits);
    let mut checkpoint = |fact| ensure(matches!(fact, Fact::Started(_)));
    let mut persist = |_: &Guard| Ok(());
    let mut host = Host::new(dir.path(), plan, &mut checkpoint, &mut persist)?;
    host.guard.rows.push(Row::default());
    let path = Path::new("/proc/self/exe");
    let sha = file_sha256(path)?;
    let mut image = launch::Image::open(path, &sha, None)?;
    let (mut pipe, peer) = UnixStream::pair()?;
    pipe.set_read_timeout(Some(Duration::from_secs(15)))?;
    image
        .command
        .args([
            "--exact",
            test_name(WRITER),
            "--ignored",
            "--nocapture",
            "--quiet",
        ])
        .current_dir(dir.path())
        .env("ST_PIPE_WRITER", "yes")
        .stdin(Stdio::from(OwnedFd::from(peer)));
    let (result, trip) = clock.supervise(|watch| {
        host.row()?.stage("artifact", &sha, watch.before()?)?;
        image.run_with_barrier(&mut host, watch, budget, &mut streams, |pid, streams| {
            synchronize(&mut pipe, pid, streams, live).map_err(|_| GuardError::Lost)
        })?;
        leaf.drained();
        ensure(watch.drained()?.usage.empty())
    });
    result?;
    assert!(trip.is_none());
    assert_eq!(sends.load(Ordering::Acquire), 1);
    Ok(host.guard.rows.remove(0))
}

fn synchronize(pipe: &mut UnixStream, pid: u32, streams: &mut Streams, live: bool) -> Result<()> {
    // Discard libtest's startup banner while the helper is blocked, before
    // it has permission to write even the first byte of the response.
    expect(pipe, b'R')?;
    streams.pump()?;
    ensure(streams.rewind((0, 0)).is_some_and(|err| err.is_empty()))?;

    for _ in 0..CAP / CHUNK {
        pipe.write_all(b"+")?;
        expect(pipe, b'W')?;
        streams.pump()?;
    }

    ensure(streams.mark() == (CAP, SCRATCH.len()) && !streams.truncated())?;
    pipe.write_all(if live { b"L" } else { b"E" })?;

    if !live {
        let pid = Pid::from_raw(pid as i32).ok_or(Error::Damaged)?;
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        let state = waitid(WaitId::Pid(pid), options).map_err(io::Error::from)?;
        ensure(state.is_some_and(|s| s.exit_status() == Some(0)))?;
    }

    Ok(())
}

#[test]
#[ignore = "fixed Rust pipe writer for the Linux launch test"]
fn writer() -> Result<()> {
    if std::env::var_os("ST_PIPE_WRITER").is_none() {
        return Ok(());
    }

    let mut pipe = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let mut stdout = io::stdout().lock();
    stdout.flush()?;
    pipe.write_all(b"R")?;
    let prefix = [HOLDS, &[b' '; 4026]].concat();

    for (i, chunk) in prefix.chunks(CHUNK).enumerate() {
        expect(&mut pipe, b'+')?;

        if i == 0 {
            io::stderr().write_all(SCRATCH)?;
        }

        stdout.write_all(chunk)?;
        stdout.flush()?;
        pipe.write_all(b"W")?;
    }

    let mut mode = [0];
    pipe.read_exact(&mut mode)?;
    stdout.write_all(b" ")?;
    stdout.flush()?;
    drop(stdout);

    if mode == *b"L" {
        expect(&mut pipe, b'F')?;
    }

    ensure(mode == *b"E")?;
    // No trailing libtest report may enter the pipe.
    std::process::exit(0)
}
