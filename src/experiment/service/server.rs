//! Bounded one-request connections. Read and write only what fits now.
//! An observer never holds the execution guard while waiting for a pipe.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::{
    Error, HomeLock, MAX_FRAME, MAX_RESPONSE, Message, Ready, Reply, Request, SOCKET, TIMEOUT,
    invalid,
    owner::Owner,
    private_home, protocol,
    transport::{self, Identity, UNKNOWN},
};

const CONNECTIONS: usize = 32;

// chmod changes ctime, so use the bound inode until the full identity is ready.
// The listener and the exclusive directory lock outlive this guard.
struct PendingSocket<'a> {
    path: &'a Path,
    bound: fs::Metadata,
    committed: bool,
}

impl Drop for PendingSocket<'_> {
    fn drop(&mut self) {
        if !self.committed
            && let Ok(current) = self.path.symlink_metadata()
            && current.file_type().is_socket()
            && (current.dev(), current.ino()) == (self.bound.dev(), self.bound.ino())
        {
            let _ = fs::remove_file(self.path);
        }
    }
}

struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
    identity: Identity,
    // Declared last. The owner's copy goes first and this one after the socket.
    lock: Arc<HomeLock>,
}

impl Endpoint {
    fn bind(dir: &Path) -> Result<Option<Self>, Error> {
        let Some(lock) = HomeLock::acquire(dir)? else {
            return Ok(None);
        };

        let path = dir.join(SOCKET);

        if path.symlink_metadata().is_ok() {
            // Ownership plus a refused connection is still insufficient if
            // the socket was replaced since our previous bind.
            let id = Identity::read(dir).map_err(|_| invalid(UNKNOWN))?;
            match transport::connect(&path, Instant::now() + TIMEOUT) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused && id.matches(&path) => {
                    fs::remove_file(&path)?
                }
                _ => return Err(invalid(UNKNOWN)),
            }
        }

        let listener = UnixListener::bind(&path)?;
        let mut pending = PendingSocket {
            path: &path,
            bound: path.symlink_metadata()?,
            committed: false,
        };
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let identity = Identity::install(dir, &pending.bound)?;
        pending.committed = true;
        drop(pending);
        Ok(Some(Self {
            listener,
            path,
            identity,
            lock: Arc::new(lock),
        }))
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if self.identity.matches(&self.path) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A replacement has installed its identity, but has not yet recovered
/// the old owner's jobs. Keep the real endpoint bound across inspection.
#[cfg(test)]
pub(in crate::experiment) fn before_recovery(dir: &Path, inspect: impl FnOnce(&HomeLock)) {
    let endpoint = Endpoint::bind(dir).unwrap().unwrap();
    inspect(&endpoint.lock);
}

#[test]
fn failed_bind_leaves_a_replacement_socket_alone() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let path = dir.path().join(SOCKET);
    let _original = UnixListener::bind(&path).unwrap();
    let guard = PendingSocket {
        path: &path,
        bound: path.symlink_metadata().unwrap(),
        committed: false,
    };
    fs::rename(&path, dir.path().join("old")).unwrap();
    let _replacement = UnixListener::bind(&path).unwrap();
    drop(guard);
    UnixStream::connect(&path).unwrap();
}

const IDLE: Duration = Duration::from_secs(600);
// A missed half-second refresh must not sever a live observer. There is no
// permanent registration or dependence on a client sending a goodbye.
const OBSERVER_GRACE: Duration = Duration::from_millis(1500);

struct Service {
    owner: Owner,
    ready: Ready,
    idle_since: Instant,
    observer_until: Instant,
    #[cfg(test)]
    drop_reply: bool,
}

impl Service {
    fn handle(&mut self, message: Message) -> Result<Reply, Error> {
        let Message { instance, request } = message;

        if matches!(request, Request::Hello) {
            return Ok(Reply::Ready(self.ready.clone()));
        }

        if instance != self.ready.instance {
            return Ok(Reply::Changed);
        }

        if matches!(request, Request::Retire) && Instant::now() < self.observer_until {
            return Err(invalid(
                "busy with a live observer. Close the view and retry",
            ));
        }

        let watching = matches!(request, Request::List { watch: true, .. });
        let attaching = matches!(request, Request::Attach(_));
        let reply = if matches!(request, Request::Start) {
            Ok(Reply::Ready(self.ready.clone()))
        } else {
            self.owner.handle(request)
        };
        self.idle_since = Instant::now();

        if (watching && reply.is_ok())
            || (attaching && matches!(&reply, Ok(Reply::Status(view)) if view.watching()))
        {
            self.observer_until = self.idle_since + OBSERVER_GRACE;
        }

        reply
    }
}

struct Peer {
    stream: UnixStream,
    expires: Instant,
    input: Vec<u8>,
    output: Vec<u8>,
    sent: usize,
    active: bool,
}

impl Peer {
    fn read(&mut self, service: &mut Service) -> io::Result<bool> {
        let mut buf = [0; 4096];
        let n = self.stream.read(&mut buf)?;

        if n == 0 || self.input.len() + n > MAX_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }

        self.input.extend_from_slice(&buf[..n]);

        if !self.input.contains(&b'\n') {
            return Ok(false);
        }

        // Do not keep a second copy of eligible source bytes while an
        // admitted job runs or a disconnected client waits for a receipt.
        let size = self.input.len();
        let message = serde_json::from_slice(&std::mem::take(&mut self.input));
        let reply = message
            .map_err(Error::from)
            .and_then(|message: Message| {
                if size > message.request.limit() {
                    return Err(invalid("request exceeds its limit"));
                }

                self.active = !matches!(message.request, Request::Hello)
                    && message.instance == service.ready.instance;
                service.handle(message)
            })
            .unwrap_or_else(|e| Reply::Error(e.to_string()));

        #[cfg(test)]
        if matches!(reply, Reply::Accepted { .. } | Reply::Planning(_))
            && std::mem::take(&mut service.drop_reply)
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }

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
    let dir = private_home()?;
    let idle = IDLE;
    #[cfg(test)]
    let idle = std::env::var("THO_TEST_IDLE_MS")
        .ok()
        .and_then(|n| n.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(idle);
    let Some(endpoint) = Endpoint::bind(&dir)? else {
        return Ok(());
    };
    let ready = Ready {
        pid: std::process::id(),
        protocol: protocol(),
        executable: super::executable()?,
        instance: endpoint.identity.instance.clone(),
    };
    let mut service = Service {
        owner: Owner::open(Arc::clone(&endpoint.lock), build, &ready.instance)?,
        ready,
        idle_since: Instant::now(),
        observer_until: Instant::now(),
        #[cfg(test)]
        drop_reply: std::env::var_os("THO_TEST_LOSE_REPLY").is_some(),
    };
    let mut peers = Vec::<Peer>::new();
    loop {
        if service.owner.tick()? {
            service.idle_since = Instant::now();
        }

        if stop.load(Ordering::Relaxed) && !service.owner.executing() {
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
            tv_nsec: if service.owner.executing() {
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
                active: false,
            });
        }

        let mut i = 0;

        while i < peers.len() {
            let p = &mut peers[i];
            let result = if p.output.is_empty() {
                match p.read(&mut service) {
                    Ok(true) => {
                        // A successful stop is also a barrier for a fresh start.
                        drop(service);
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
                if p.active {
                    service.idle_since = Instant::now();
                }

                peers.swap_remove(i);
            } else {
                i += 1;
            }
        }

        // Admission and retirement share the same loop. A frame which has
        // not reached handle() by this point has made no changes.
        if !service.owner.executing()
            && !peers.iter().any(|p| p.active)
            && service.idle_since.max(service.observer_until).elapsed() >= idle
        {
            #[cfg(test)]
            super::super::tests::checkpoint("idle-exit");
            return Ok(());
        }
    }
}
