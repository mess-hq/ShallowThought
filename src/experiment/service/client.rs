//! Discovery never launches. Managed requests may start or cooperatively
//! replace an owner, but the startup handshake contains no experiment action.

use std::io::{self, Read};
use std::os::fd::RawFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::super::store::DirectoryLock;
use super::lock::unowned;
use super::transport::{Failure, Identity, UNKNOWN, call};
use super::{
    Error, HomeAccess, Ready, Reply, Request, SOCKET, TIMEOUT, executable, home, invalid, protocol,
    registry::Registry, view,
};

// The owner can outlive the caller by many minutes. Do not retain the
// caller's extra pipe ends or file locks, or change the caller's fd flags.
fn isolate_descriptors(cmd: &mut Command) -> io::Result<()> {
    let dir = if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    let mut descriptors = Vec::new();

    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        if let Some(fd) = name.to_str().and_then(|n| n.parse::<RawFd>().ok())
            && fd > 2
        {
            descriptors.push(fd);
        }
    }

    // SAFETY: The child only traverses preallocated data, calls fcntl and
    // reads errno. CLOEXEC keeps the spawn error channel usable until exec.
    unsafe { cmd.pre_exec(move || mark_close_on_exec(&descriptors)) };
    Ok(())
}

fn mark_close_on_exec(descriptors: &[RawFd]) -> io::Result<()> {
    for &fd in descriptors {
        loop {
            // SAFETY: F_SETFD takes an integer flag and accepts raw numbers.
            // The directory iterator's own descriptor may already be closed.
            if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != -1 {
                break;
            }

            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EBADF) => break,
                Some(libc::EINTR) => continue,
                _ => return Err(error),
            }
        }
    }

    Ok(())
}

fn launch(dir: &Path) -> Result<Child, Error> {
    let mut cmd = Command::new(std::env::current_exe()?);
    isolate_descriptors(&mut cmd)?;
    #[cfg(not(test))]
    cmd.args(["daemon", "serve"]);
    // Re-enter the same dispatch path in the checkpoint test executable.
    #[cfg(test)]
    cmd.args([
        "--exact",
        "experiment::tests::interruptions::worker",
        "--nocapture",
    ])
    .env("THO_TEST_MODE", "cli")
    .env("THO_TEST_ARGS", "tho daemon serve")
    .env_remove("THO_TEST_POINT");
    Ok(cmd
        .current_dir("/")
        .env("THO_HOME", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?)
}

fn check_child(child: &mut Option<Child>) -> Result<(), Error> {
    if let Some(candidate) = child
        && let Some(exit) = candidate.try_wait()?
    {
        let mut diagnostic = String::new();

        if let Some(stderr) = candidate.stderr.take() {
            stderr.take(4096).read_to_string(&mut diagnostic)?;
        }

        *child = None;
        if !exit.success() {
            return Err(invalid(format!(
                "could not start experiment owner ({}). Check private history and retry",
                diagnostic.trim()
            )));
        }
    }

    Ok(())
}

/// One limit on the whole exchange, whatever it has to wait for.
struct Deadline {
    limit: Duration,
    until: Instant,
}

impl Deadline {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            until: Instant::now() + limit,
        }
    }

    fn check(&self) -> Result<Duration, Error> {
        let left = self.until.saturating_duration_since(Instant::now());

        if left.is_zero() {
            return Err(invalid(format!(
                "owner did not respond within {} seconds. Preserve existing work and check tho list before retrying",
                self.limit.as_secs()
            )));
        }

        Ok(left)
    }

    fn pause(&self) -> Result<(), Error> {
        thread::sleep(self.check()?.min(Duration::from_millis(25)));
        Ok(())
    }
}

enum State {
    Offline(DirectoryLock),
    Live(Ready),
    Changing,
}

fn probe(dir: &Path, until: Instant) -> Result<State, Error> {
    if let Some(lock) = unowned(dir)? {
        return Ok(State::Offline(lock));
    }

    let Ok(identity) = Identity::read(dir) else {
        // The lock precedes bind and identity installation. Never send a
        // request to a socket that cannot be tied to this private home.
        return Ok(State::Changing);
    };
    #[cfg(test)]
    super::super::tests::checkpoint("negotiating");
    match call(dir, "", &Request::Hello, until) {
        Ok(Reply::Ready(ready)) => {
            // An idle exit or stale-socket recovery may have replaced the
            // endpoint between reading its marker and connecting.
            match Identity::read(dir) {
                Ok(current) if current.instance == ready.instance => Ok(State::Live(ready)),
                Ok(current) if current.instance == identity.instance => Err(invalid(UNKNOWN)),
                _ => Ok(State::Changing),
            }
        }
        Err(Failure::Before(_) | Failure::Lost(_)) => Ok(State::Changing),
        _ => Err(invalid(UNKNOWN)),
    }
}

/// Discovery never starts, retires or replaces an owner. The result is
/// advisory. A confirmation still competes for the slot at admission.
pub(in crate::experiment) fn qualification_ready(
    dir: &Path,
    report: &str,
) -> Result<(), &'static str> {
    const BUSY: &str =
        "Cannot confirm a free execution slot. Check tho list and outstanding planning work";
    const OWNER: &str =
        "Cannot verify the current owner. Check tho daemon status with the reviewed build";
    const INSTALL: &str = "The current owner cannot verify this boundary. Check its reviewed installation and delegation";
    let until = Deadline::new(TIMEOUT).until;
    match probe(dir, until).map_err(|_| OWNER)? {
        State::Offline(_guard) => {
            if let Some(index) = Registry::history(dir).map_err(|_| BUSY)? {
                super::owner::managed_slot(&index, None).map_err(|_| BUSY)?;
            }

            Ok(())
        }
        State::Live(ready)
            if ready.protocol == protocol()
                && ready.executable == executable().map_err(|_| OWNER)? =>
        {
            match call(dir, &ready.instance, &Request::QualificationStatus, until) {
                Ok(Reply::QualificationBoundary(Some(sha))) if sha == report => Ok(()),
                Ok(Reply::QualificationBoundary(_)) => Err(INSTALL),
                Err(Failure::Rejected(_)) => Err(BUSY),
                _ => Err(OWNER),
            }
        }
        _ => Err(OWNER),
    }
}

fn offline(dir: Option<&Path>, request: &Request) -> Result<Reply, Error> {
    match request {
        Request::Hello => Ok(Reply::Stopped),
        Request::Stop => Err(invalid("daemon is not running")),
        _ => {
            let registry = dir.map(Registry::history).transpose()?.flatten();
            view::history(registry.as_ref(), request)
        }
    }
}

fn recorded_receipt(dir: &Path, out: &Path, inputs: &str) -> Result<Reply, Error> {
    let missing = || invalid("owner stopped before acknowledgement");
    let index = Registry::history(dir)?.ok_or_else(missing)?;
    let entry = index
        .find(out.to_str().ok_or_else(missing)?)?
        .ok_or_else(missing)?;

    if !entry.provisional
        && let Ok(store) = entry.open(true)
        && store.identity()? == inputs
    {
        return Ok(super::owner::accepted(&store));
    }

    Err(invalid(format!(
        "inspect tho status {} before retrying",
        entry.id
    )))
}

pub(super) fn inspect(request: &Request) -> Result<Reply, Error> {
    inspect_within(request, TIMEOUT)
}

pub(super) fn inspect_within(request: &Request, limit: Duration) -> Result<Reply, Error> {
    interact(request, false, &Deadline::new(limit), None)
}

pub(super) fn managed(request: &Request) -> Result<Reply, Error> {
    interact(request, true, &Deadline::new(TIMEOUT), None)
}

pub(super) fn planning(request: &Request, cancel: &AtomicBool) -> Result<Reply, Error> {
    interact(request, true, &Deadline::new(TIMEOUT), Some(cancel))
}

fn interact(
    request: &Request,
    ensure: bool,
    deadline: &Deadline,
    cancel: Option<&AtomicBool>,
) -> Result<Reply, Error> {
    let unsent = |e: Error| match request {
        Request::Submit { .. } => invalid(format!(
            "submission not sent ({e}). Inspect tho list before retrying"
        )),
        _ => e,
    };
    let attaching = matches!(request, Request::Attach(_));

    let access = if ensure && !attaching {
        HomeAccess::Manage
    } else {
        HomeAccess::Inspect
    };

    let Some(dir) = home(access).map_err(unsent)? else {
        return offline(None, request);
    };
    // A compatible owner can reconcile and display its own evidence. Asking
    // it to retire here would conflict with the menu's live observation.
    let executable = (access == HomeAccess::Manage)
        .then(executable)
        .transpose()
        .map_err(unsent)?;
    let mut candidate = None;
    let mut lost = false;
    let mut rejected = false;
    let mut changing_since = None;
    let result = (|| loop {
        deadline.check()?;
        check_child(&mut candidate)?;

        let ready = match probe(&dir, deadline.until)? {
            State::Offline(guard) => {
                if !ensure {
                    return offline(Some(&dir), request);
                }

                if attaching {
                    let reply = offline(Some(&dir), request)?;
                    if matches!(&reply, Reply::Status(view) if view.complete()) {
                        return Ok(reply);
                    }
                }

                if let Ok(meta) = dir.join(SOCKET).symlink_metadata() {
                    use std::os::unix::fs::FileTypeExt;

                    if !meta.file_type().is_socket() {
                        return Err(invalid("refusing to replace a non-socket endpoint"));
                    }

                    Identity::read(&dir).map_err(|_| invalid(UNKNOWN))?;
                    // A crash after sending a frame is not permission to
                    // recreate a reservation that may never have frozen.
                    if lost && let Request::Submit { out, inputs, .. } = request {
                        return recorded_receipt(&dir, out, inputs);
                    }
                }

                drop(guard);

                if candidate.is_none() {
                    candidate = Some(launch(&dir)?);
                }

                deadline.pause()?;
                continue;
            }
            State::Changing => {
                if changing_since.get_or_insert_with(Instant::now).elapsed()
                    >= Duration::from_secs(1)
                    && dir.join(SOCKET).symlink_metadata().is_ok()
                    && Identity::read(&dir).is_err()
                {
                    return Err(invalid(UNKNOWN));
                }

                deadline.pause()?;
                continue;
            }
            State::Live(ready) => ready,
        };

        // The child which won is independent. Reap any losing contender.
        if let Some(child) = &candidate
            && child.id() != ready.pid
        {
            deadline.pause()?;
            continue;
        }

        candidate = None;

        if matches!(request, Request::Hello) {
            return Ok(Reply::Ready(ready));
        }

        let incompatible = ready.protocol != protocol()
            || executable
                .as_ref()
                .is_some_and(|id| *id != ready.executable);

        if incompatible && !ensure {
            return Err(invalid(UNKNOWN));
        }

        let action = if incompatible {
            &Request::Retire
        } else {
            request
        };

        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(invalid("planning cancelled before dispatch"));
        }

        match call(&dir, &ready.instance, action, deadline.until) {
            Ok(Reply::Changed) | Err(Failure::Before(_)) => deadline.pause()?,
            Ok(Reply::Stopped) if incompatible => continue,
            Ok(_) if incompatible => return Err(invalid(UNKNOWN)),
            Ok(reply) => return Ok(reply),
            Err(Failure::Rejected(error)) => {
                rejected = !incompatible;
                return Err(error);
            }
            Err(Failure::Lost(_)) if incompatible => {
                return Err(invalid(
                    "handoff unconfirmed. Check tho daemon status before retrying",
                ));
            }
            Err(Failure::Lost(_)) => {
                lost = request.lost_receipt(lost)?;
                deadline.pause()?;
            }
        }
    })();
    if lost {
        result.map_err(|e| {
            invalid(format!(
                "acceptance unconfirmed ({e}). Check tho list before retrying the same destination"
            ))
        })
    } else if !rejected {
        result.map_err(unsent)
    } else {
        result
    }
}

pub(crate) fn admin(request: Request) -> Result<String, Error> {
    let reply = if matches!(request, Request::Start) {
        managed(&request)?
    } else {
        inspect(&request)?
    };
    match reply {
        Reply::Ready(info) => Ok(format!("daemon ready (pid {})", info.pid)),
        Reply::Stopped => Ok("daemon stopped".into()),
        _ => Err(invalid(UNKNOWN)),
    }
}
