//! One absolute deadline covers the entire exchange, including a full accept
//! backlog and a peer which only sends a byte at a time.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};
use serde::{Deserialize, Serialize};

use super::{Error, MAX_REQUEST, MAX_RESPONSE, Reply, Request, SOCKET, invalid};

#[derive(Serialize, Deserialize)]
pub(super) struct Identity {
    pub instance: String,
    device: u64,
    inode: u64,
    changed: (i64, i64),
}

pub(super) const MARKER: &str = "daemon.identity";
pub(super) const UNKNOWN: &str =
    "cannot verify the existing owner. Preserve its files and check with the original tho build";

impl Identity {
    pub fn new(path: &Path, instance: String) -> Result<Self, Error> {
        let meta = path.symlink_metadata()?;

        if !meta.file_type().is_socket() {
            return Err(invalid("refusing to replace a non-socket endpoint"));
        }

        if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
            return Err(invalid(UNKNOWN));
        }

        Ok(Self {
            instance,
            device: meta.dev(),
            inode: meta.ino(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    pub fn matches(&self, path: &Path) -> bool {
        Self::new(path, String::new()).is_ok_and(|id| {
            (self.device, self.inode, self.changed) == (id.device, id.inode, id.changed)
        })
    }

    pub fn read(dir: &Path) -> Result<Self, Error> {
        let marker = dir.join(MARKER);

        if !marker.symlink_metadata()?.is_file() {
            return Err(invalid(UNKNOWN));
        }

        let id: Self = serde_json::from_reader(File::open(marker)?.take(1024))?;

        if id.instance.is_empty() || !id.matches(&dir.join(SOCKET)) {
            return Err(invalid(UNKNOWN));
        }

        Ok(id)
    }

    pub fn install(dir: &Path, bound: &std::fs::Metadata) -> Result<Self, Error> {
        let mut file = tempfile::Builder::new().rand_bytes(24).tempfile_in(dir)?;
        let nonce = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid(UNKNOWN))?;
        let id = Self::new(&dir.join(SOCKET), nonce.into())?;

        if (id.device, id.inode) != (bound.dev(), bound.ino()) {
            return Err(invalid(UNKNOWN));
        }

        serde_json::to_writer(&mut file, &id)?;
        file.persist(dir.join(MARKER)).map_err(|e| e.error)?;
        Ok(id)
    }
}

fn remaining(until: Instant) -> io::Result<Timespec> {
    until
        .checked_duration_since(Instant::now())
        .and_then(|time| Timespec::try_from(time).ok())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

fn wait(stream: &UnixStream, event: PollFlags, until: Instant) -> io::Result<()> {
    loop {
        let mut fds = [PollFd::new(stream, event)];
        match poll(&mut fds, Some(&remaining(until)?)) {
            Ok(0) => return Err(io::ErrorKind::TimedOut.into()),
            Ok(_) => return Ok(()),
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

pub(super) fn connect(path: &Path, until: Instant) -> io::Result<UnixStream> {
    let fd = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(true)?;

    match net::connect(&stream, &SocketAddrUnix::new(path)?) {
        Ok(()) => {}
        Err(rustix::io::Errno::INPROGRESS) => {
            wait(&stream, PollFlags::OUT, until)?;
            net::sockopt::socket_error(&stream)??;
        }
        Err(e) => return Err(e.into()),
    }

    Ok(stream)
}

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("{0}")]
    Before(#[from] io::Error),
    #[error("reply lost ({0})")]
    Lost(io::Error),
    #[error("{0}")]
    Rejected(#[from] Error),
}

pub(super) fn call(
    dir: &Path,
    instance: &str,
    request: &Request,
    until: Instant,
) -> Result<Reply, Failure> {
    let mut frame = serde_json::to_vec(&super::Message {
        instance: instance.into(),
        request,
    })
    .map_err(|_| invalid("request not sent. Use UTF-8 for managed paths"))?;
    frame.push(b'\n');

    if frame.len() > MAX_REQUEST {
        return Err(invalid("request not sent. Shorten the paths or tool search list").into());
    }

    let mut stream = connect(&dir.join(SOCKET), until)?;
    let mut rest = &frame[..];

    while !rest.is_empty() {
        wait(&stream, PollFlags::OUT, until)?;
        match stream.write(rest) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero).into()),
            Ok(n) => rest = &rest[n..],
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e.into()),
        }
    }

    // The final newline is the admission boundary. A later failure cannot
    // tell the client whether a durable action took effect.
    let reply = read_reply(&mut stream, until).map_err(Failure::Lost)?;
    match reply {
        Reply::Error(reason) => Err(invalid(reason).into()),
        other => Ok(other),
    }
}

fn read_reply(stream: &mut UnixStream, until: Instant) -> io::Result<Reply> {
    let mut frame = Vec::new();
    let mut buf = [0; 8192];

    while frame.len() < MAX_RESPONSE {
        wait(stream, PollFlags::IN, until)?;
        match stream.read(&mut buf) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                frame.extend_from_slice(&buf[..n]);
                if buf[..n].contains(&b'\n') {
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e),
        }
    }

    if frame.len() > MAX_RESPONSE || !frame.ends_with(b"\n") {
        return Err(io::ErrorKind::InvalidData.into());
    }

    serde_json::from_slice(&frame).map_err(|_| io::ErrorKind::InvalidData.into())
}
