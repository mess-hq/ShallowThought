//! Bounded one-request connections. Read and write only what fits now.
//! An observer never holds the execution guard while waiting for a pipe.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::{
    Error, MAX_REQUEST, MAX_RESPONSE, Reply, SOCKET, TIMEOUT, home, invalid, owner::Owner,
};

const CONNECTIONS: usize = 32;

struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    _lock: File,
}

impl Endpoint {
    fn bind(dir: &std::path::Path) -> Result<Self, Error> {
        let lock = File::open(dir)?;
        lock.try_lock()
            .map_err(|e| invalid(format!("daemon already running or starting ({e})")))?;
        let path = dir.join(SOCKET);
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.file_type().is_socket() {
                return Err(invalid("refusing to replace a non-socket endpoint"));
            }
            match UnixStream::connect(&path) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => fs::remove_file(&path)?,
                Ok(_) => return Err(invalid("daemon already serving this endpoint")),
                Err(e) => return Err(e.into()),
            }
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let socket = path.symlink_metadata()?;
        Ok(Self {
            listener,
            path,
            identity: (socket.dev(), socket.ino()),
            _lock: lock,
        })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Ok(meta) = self.path.symlink_metadata()
            && meta.file_type().is_socket()
            && self.identity == (meta.dev(), meta.ino())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

struct Peer {
    stream: UnixStream,
    expires: Instant,
    input: Vec<u8>,
    output: Vec<u8>,
    sent: usize,
}

impl Peer {
    fn read(&mut self, owner: &mut Owner) -> io::Result<bool> {
        let mut buf = [0; 4096];
        let n = self.stream.read(&mut buf)?;
        if n == 0 || self.input.len() + n > MAX_REQUEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.input.extend_from_slice(&buf[..n]);
        if !self.input.contains(&b'\n') {
            return Ok(false);
        }
        let reply = serde_json::from_slice(&self.input)
            .map_err(Error::from)
            .and_then(|request| owner.handle(request))
            .unwrap_or_else(|e| Reply::Error(e.to_string()));
        self.output = serde_json::to_vec(&reply)?;
        if self.output.len() >= MAX_RESPONSE {
            self.output = serde_json::to_vec(&Reply::Error(
                "response too large. Inspect individual run IDs".into(),
            ))?;
        }
        self.output.push(b'\n');
        self.expires = Instant::now() + TIMEOUT;
        Ok(matches!(reply, Reply::Stopped))
    }

    fn write(&mut self) -> io::Result<()> {
        self.sent += self.stream.write(&self.output[self.sent..])?;
        Ok(())
    }
}

pub(crate) fn serve(build: &str, stop: &AtomicBool) -> Result<(), Error> {
    rustix::process::setsid().map_err(io::Error::from)?;
    let dir = home(true)?;
    let endpoint = Endpoint::bind(&dir)?;
    let mut owner = Owner::open(&dir, build)?;
    let mut peers = Vec::<Peer>::new();
    loop {
        owner.tick()?;
        if stop.load(Ordering::Relaxed) && !owner.executing() {
            return Ok(());
        }
        let mut fds = Vec::with_capacity(peers.len() + 1);
        if peers.len() < CONNECTIONS {
            fds.push(PollFd::new(&endpoint.listener, PollFlags::IN));
        }
        for p in &peers {
            let interest = if p.output.is_empty() {
                PollFlags::IN
            } else {
                PollFlags::OUT
            };
            fds.push(PollFd::new(&p.stream, interest));
        }
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: if owner.executing() {
                10_000_000
            } else {
                200_000_000
            },
        };
        match poll(&mut fds, Some(&timeout)) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(io::Error::from(e).into()),
            Ok(_) => {}
        }
        drop(fds);
        if peers.len() < CONNECTIONS
            && let Ok((stream, _)) = endpoint.listener.accept()
            && stream.set_nonblocking(true).is_ok()
        {
            peers.push(Peer {
                stream,
                expires: Instant::now() + TIMEOUT,
                input: vec![],
                output: vec![],
                sent: 0,
            });
        }
        let mut i = 0;
        while i < peers.len() {
            let p = &mut peers[i];
            let result = if p.output.is_empty() {
                match p.read(&mut owner) {
                    Ok(true) => {
                        // A successful stop is also a barrier for a fresh start.
                        drop(owner);
                        drop(endpoint);
                        p.write()?;
                        return Ok(());
                    }
                    Ok(false) => Ok(()),
                    Err(e) => Err(e),
                }
            } else {
                p.write()
            };
            if result.is_err_and(|e| e.kind() != io::ErrorKind::WouldBlock)
                || Instant::now() >= p.expires
                || (p.sent > 0 && p.sent == p.output.len())
            {
                peers.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}
