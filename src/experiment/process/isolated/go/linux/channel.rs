//! An inherited socket is the sole command channel. Peers must be a
//! parent and child running this same image. Neither a saved request nor
//! invoking an internal command with a pipe grants execution.

use rustix::process::{self, WaitOptions};
use serde::de::DeserializeOwned;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Child;

use super::*;

const CAP: usize = 1 << 20;

pub(super) fn spawn(dir: &Path, guard: bool) -> Result<(UnixStream, Child)> {
    let (socket, child) = UnixStream::pair()?;
    configure(&socket)?;
    configure(&child)?;
    let exe = std::env::current_exe()?;
    let process = Command::new(exe)
        .current_dir(dir)
        .env_clear()
        .args(["boundary", if guard { "guard" } else { "owner" }])
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok((socket, process))
}

fn configure(socket: &UnixStream) -> io::Result<()> {
    socket.set_read_timeout(Some(Duration::from_secs(90)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))
}

pub(super) fn parent(guard: bool) -> Result<UnixStream> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    configure(&socket)?;
    let peer = rustix::net::sockopt::socket_peercred(&socket).map_err(io::Error::from)?;
    ensure(
        process::getppid() == Some(peer.pid)
            && peer.uid == process::geteuid()
            && !peer.uid.is_root(),
    )?;
    let parent = PathBuf::from(format!("/proc/{}", peer.pid.as_raw_nonzero()));

    for name in ["exe", "ns/user", "ns/mnt", "ns/net"] {
        let a = fs::metadata(parent.join(name))?;
        let b = fs::metadata(Path::new("/proc/self").join(name))?;
        ensure((a.dev(), a.ino()) == (b.dev(), b.ino()))?;
    }

    if guard {
        isolate()?;
    }

    Ok(socket)
}

// Authenticate the parent while still in its user namespace. Its
// /proc links need not be accessible once we enter a child namespace.
fn isolate() -> Result<()> {
    use rustix::thread::{UnshareFlags as Flags, unshare_unsafe};

    let uid = process::geteuid().as_raw();
    let gid = process::getegid().as_raw();
    let links = ["user", "mnt", "net"].map(|name| format!("/proc/self/ns/{name}"));
    let original = links.each_ref().map(fs::read_link);
    let flags = Flags::NEWUSER | Flags::NEWNS | Flags::NEWNET;
    // SAFETY: The dedicated guard runs this once before starting any
    // threads. The flags leave its descriptor table shared and intact.
    unsafe { unshare_unsafe(flags) }.map_err(io::Error::from)?;
    fs::write("/proc/self/setgroups", "deny")?;
    fs::write("/proc/self/uid_map", format!("0 {uid} 1\n"))?;
    fs::write("/proc/self/gid_map", format!("0 {gid} 1\n"))?;

    for (link, before) in links.iter().zip(original) {
        ensure(fs::read_link(link)? != before?)?;
    }

    ensure(
        process::geteuid().is_root()
            && Command::new(host::MOUNT)
                .args(["-i", "--make-rprivate", "/"])
                .stdin(Stdio::null())
                .status()?
                .success(),
    )
}

pub(super) fn send(mut socket: &UnixStream, message: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(message)?;
    ensure(bytes.len() <= CAP)?;
    socket.write_all(&(bytes.len() as u32).to_be_bytes())?;
    socket.write_all(&bytes)?;
    Ok(())
}

pub(super) fn receive<T: DeserializeOwned>(mut socket: &UnixStream) -> Result<T> {
    let mut len = [0; 4];
    socket.read_exact(&mut len)?;
    let size = u32::from_be_bytes(len) as usize;
    ensure(size > 0 && size <= CAP)?;
    let mut bytes = vec![0; size];
    socket.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub(super) fn save(dir: &Path, name: &str, evidence: &impl Serialize) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, evidence)?;
    file.as_file().sync_all()?;
    file.persist(dir.join(name)).map_err(|e| e.error)?;
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

pub(super) fn reserve(dir: &Path, name: &str, record: &impl Serialize) -> Result<String> {
    let mut file = fs::File::create_new(dir.join(name))?;
    let bytes = serde_json::to_vec(record)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    Ok(digest(&bytes))
}

pub(super) fn reap() -> Result<Vec<(i32, Exit)>> {
    let start = Instant::now();
    let mut children = Vec::new();

    while start.elapsed() < Duration::from_secs(3) {
        match process::wait(WaitOptions::NOHANG) {
            Ok(Some((pid, status))) => {
                let exit = match (status.exit_status(), status.terminating_signal()) {
                    (Some(code), None) => Exit::Code(code),
                    (None, Some(signal)) => Exit::Signal(signal),
                    _ => return Err(Error::Held),
                };

                children.push((pid.as_raw_nonzero().get(), exit));
            }
            Ok(None) => std::thread::park_timeout(Duration::from_millis(2)),
            Err(rustix::io::Errno::INTR) => continue,
            Err(rustix::io::Errno::CHILD) => return Ok(children),
            Err(e) => return Err(io::Error::from(e).into()),
        }
    }

    Err(Error::Held)
}

pub(super) fn subreaper() -> Result<()> {
    process::set_child_subreaper(Some(process::getpid())).map_err(io::Error::from)?;
    ensure(
        process::child_subreaper()
            .map_err(io::Error::from)?
            .is_some(),
    )
}

pub(super) fn wait(child: &mut Child) -> Result<Exit> {
    let status = child.wait()?;
    status
        .code()
        .map(Exit::Code)
        .or_else(|| status.signal().map(Exit::Signal))
        .ok_or(Error::Held)
}
