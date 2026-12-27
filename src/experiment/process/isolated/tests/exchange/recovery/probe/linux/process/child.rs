//! The writer is the real parent. It holds the pipe until killed at one
//! of the two checkpoints, or explicitly asked to finish the control.

use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;

use super::*;

const PRESSURE: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::fixture::pressure";
const DOUBLE: &str = "experiment::process::isolated::tests::exchange::recovery::probe::linux::process::child::stand_in";

#[test]
#[ignore = "disposable journal owner"]
fn owner() -> Result<()> {
    let Ok(raw) = std::env::var("LOSS_TICKET") else {
        return Ok(());
    };
    let ticket: Ticket = serde_json::from_str(&raw)?;
    let dir = std::env::current_dir()?;
    let mut writer = Writer::open(&dir)?;
    let mut control = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    expect(&mut control, b'L')?;
    let mine = writer.claim(
        ticket.manifest()?,
        b"scratch".to_vec(),
        now_ms().map_err(|_| Error::Lost)? + WALL_US / 1000,
    )?;
    writer.checkpoint(mine, Fact::Dispatch(ticket.attempt_id.clone()))?;

    let mut child = command(&ticket)?
        .process_group(0)
        .env("LOSS_ATTEMPT", &ticket.attempt_id)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    let group = child.id() as i32;
    control.write_all(b"P")?;
    control.write_all(&group.to_le_bytes())?;
    expect(&mut control, b'C')?;

    if ticket.case.started() {
        writer.checkpoint(mine, Fact::Started(group))?;
        control.write_all(b"B")?;
    } else {
        control.write_all(b"I")?;
    }

    if ticket.case != Case::Healthy {
        // Even a late or unexpected message cannot complete a loss attempt.
        let _ = control.read(&mut [0]);
        return Err(Error::Lost);
    }

    expect(&mut control, b'F')?;
    drop(child.stdin.take());
    // Report the wait result even on abnormal exit or a subsequent
    // journal failure. A wait alone is never a completion receipt.
    let status = child.wait()?;
    control.write_all(b"E")?;
    control.write_all(&group.to_le_bytes())?;
    control.write_all(&status.into_raw().to_le_bytes())?;

    if !status.success() {
        return Err(Error::Lost);
    }

    let completion = Completion {
        ticket,
        group,
        exit_code: 0,
    };
    writer.checkpoint(mine, Fact::ProbeCompleted(completion))
}

fn command(ticket: &Ticket) -> Result<Command> {
    match (ticket.origin, std::env::var_os("LOSS_LEAF")) {
        (Origin::Linux, Some(leaf)) => confined(Path::new(&leaf), ticket.case).map_err(Error::Io),
        (Origin::Synthetic, None) => {
            let mut command = helper(DOUBLE)?;
            command.env(
                "LOSS_DOUBLE",
                match ticket.case {
                    Case::Healthy => "healthy",
                    Case::Memory(_) => "memory",
                    _ => "loss",
                },
            );
            Ok(command)
        }
        _ => Err(Error::Lost),
    }
}

fn confined(leaf: &Path, case: Case) -> io::Result<Command> {
    let mut command = helper(PRESSURE)?;
    let procs = fs::OpenOptions::new()
        .write(true)
        .open(leaf.join("cgroup.procs"))?;

    let load = match case {
        Case::Healthy => "Healthy",
        Case::Busy(_) => "Busy",
        Case::Idle(_) => "Idle",
        Case::Memory(_) => "Memory",
    };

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

#[test]
#[ignore = "pipe-only child for the ordinary regression"]
fn stand_in() -> io::Result<()> {
    let Ok(kind) = std::env::var("LOSS_DOUBLE") else {
        return Ok(());
    };
    // Count what actually reached the child independently of the guard.
    fs::File::create_new("spawned")?;
    let mut witness = fixture::gate()?;
    fs::File::create_new("released")?;
    witness.write_all(b"R")?;
    assert_eq!(io::stdin().read(&mut [0])?, 0);

    if Path::new("missing-reply").try_exists()? {
        witness.shutdown(Shutdown::Write)?;
    } else if Path::new("wrong-reply").try_exists()? {
        witness.write_all(b"X")?;
    } else {
        witness.write_all(b"S")?;
    }

    match kind.as_str() {
        "healthy" => {
            expect(&mut witness, b'D')?;

            if Path::new("fail-control").try_exists()? {
                return Err(io::Error::other("injected failed control"));
            }
        }
        "memory" => {
            expect(&mut witness, b'M')?;
            fs::File::create_new("memory")?;
        }
        _ => {}
    }

    Ok(())
}
