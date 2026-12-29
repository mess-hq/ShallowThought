//! Only the outside parent owns the interrupt handle. Never signal a
//! recorded PID. Establish that the selected guard became our child and
//! that its private mounts, leaves and files disappeared independently.

use super::*;
use std::os::unix::fs::MetadataExt;
use std::process::Child;

use observation::Loss;

pub(super) fn interrupt(
    lab: &Path,
    parent: &Path,
    start: &Start,
    limited: &Row,
    cancel: &AtomicBool,
) -> Result<(Prefix, Row, Loss)> {
    let (socket, mut owner) = channel::spawn(lab, false)?;
    let result = verify(lab, parent, start, limited, &socket, &mut owner, cancel);

    if result.is_err() {
        // Closing the pipe prevents permission for any subsequent probe.
        drop(socket);
        let _ = owner.wait();
        let _ = channel::reap();
    }

    result
}

fn verify(
    lab: &Path,
    parent: &Path,
    start: &Start,
    limited: &Row,
    socket: &UnixStream,
    owner: &mut Child,
    cancel: &AtomicBool,
) -> Result<(Prefix, Row, Loss)> {
    let dir = lab.join(NORMAL);
    channel::send(socket, start)?;
    let prefix: Prefix = channel::receive(socket)?;
    channel::reserve(lab, "received.json", &prefix)?;
    let c = &start.candidate;
    let artifact = observation::built(c, &prefix.build)?;
    observation::permitted(c, &artifact, &prefix.outside, &prefix.view)?;
    observation::live(c, &artifact, &prefix.output)?;
    let guard: i32 = read(&dir, "guard.json")?;
    ensure(
        guard > 1
            && prefix.guard == guard
            && prefix.outside.owner == owner.id() as i32
            && !cancel.load(Ordering::Acquire),
    )?;
    let ns = PathBuf::from(format!("/proc/{guard}/ns/mnt"));
    let isolated = fs::metadata(&ns)?.ino();
    ensure(isolated != fs::metadata("/proc/self/ns/mnt")?.ino())?;
    channel::send(socket, &true)?;
    let (pid, marker) = active(&dir, owner, cancel)?;
    let phase: Row = read(&dir, "phase-4.json")?;
    let [step] = phase.steps.as_slice() else {
        return Err(Error::Damaged);
    };
    ensure(
        pid > 1
            && step.started
            && step.spawned == Some(pid)
            && step.reaped.is_none()
            && marker == digest(b"active\n")
            && step.executed_sha256.as_ref() == Some(&artifact),
    )?;
    let leaf = parent.join(tree(&phase)?);
    let active_image = file_sha256(Path::new(&format!("/proc/{pid}/exe")))?;
    let members = boundary::members(&leaf)?;
    ensure(
        active_image == artifact
            && members == [pid]
            && boundary::counter(&leaf, "pids.current", "")? > 0,
    )?;
    ensure(!cancel.load(Ordering::Acquire))?;
    owner.kill()?;
    let exit = channel::wait(owner)?;
    channel::reserve(lab, "owner-exit.json", &exit)?;
    let children = channel::reap()?;
    channel::reserve(lab, "adopted.json", &children)?;
    let [(adopted, status)] = children.as_slice() else {
        return Err(Error::Held);
    };
    let claim: String = read(&dir, "disposed.json")?;
    ensure(*adopted == guard && claim == NORMAL && exit == Exit::Signal(9))?;
    let loss: Row = read(&dir, "phase-4.json")?;
    ensure(
        loss.tree == phase.tree
            && !ns.try_exists()?
            && !Path::new(&format!("/proc/{pid}")).try_exists()?,
    )?;
    let mut leaves = Vec::new();

    for row in [limited, &prefix.build, &prefix.view, &prefix.output, &loss] {
        let name = tree(row)?;
        ensure(!parent.join(name).try_exists()?)?;
        leaves.push(name.into());
    }

    leaves.sort();

    for path in [lab.join(LIMITED), dir] {
        ensure(
            fs::read_dir(path)?.all(|f| f.is_ok_and(|f| f.file_type().is_ok_and(|t| t.is_file()))),
        )?;
    }

    Ok((
        prefix,
        loss,
        Loss {
            active_pid: pid,
            active_image,
            marker_sha256: marker,
            live_members: members,
            owner_exit: exit,
            adopted_guard: Closed {
                claim,
                guard,
                exit: *status,
                disposed: true,
            },
            no_children: true,
            leaves_gone: leaves,
            trees_gone: true,
            namespace_gone: true,
        },
    ))
}

fn tree(row: &Row) -> Result<&str> {
    row.tree
        .as_deref()
        .filter(|name| name.starts_with(".tho-") && recipe::package(name) && !name.contains('/'))
        .ok_or(Error::Lost)
}

fn active(dir: &Path, owner: &mut Child, cancel: &AtomicBool) -> Result<(i32, String)> {
    let start = Instant::now();

    while start.elapsed() < Duration::from_secs(30) {
        ensure(!cancel.load(Ordering::Acquire) && owner.try_wait()?.is_none())?;

        if dir.join("active.json").try_exists()? {
            return read(dir, "active.json");
        }

        std::thread::park_timeout(Duration::from_millis(2));
    }

    Err(Error::Held)
}
