//! The trusted launcher is the post-fork child, before exec. No libtest
//! protocol crosses a workload stream. The kernel stops the new image once
//! before its first instruction, including an image that exits immediately.

use std::fs::File;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ExitStatus};

use crate::experiment::process::isolated::{
    confine::{confine, resources},
    streams::Streams,
};
use rustix::process::{Pid, Signal, getpid, getppid, set_parent_process_death_signal};

use super::*;
use rustix::process::{WaitId, WaitIdOptions, waitid};
use timer::Watch;

pub(in crate::experiment) trait Progress: Send {
    fn row(&mut self) -> Result<&mut Row>;
    fn started(&mut self) -> Result<()>;
    fn persist(&mut self) -> Result<()>;
    fn trace(&self) -> Trace;
    fn observed(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn spawn<T>(&mut self, start: impl FnOnce(&mut Self) -> io::Result<T>) -> Result<T> {
        match start(self) {
            Ok(child) => Ok(child),
            Err(error) => {
                self.row()?.step()?.spawn_failed = true;
                Err(error.into())
            }
        }
    }
}

pub(in crate::experiment::process::isolated) struct Image {
    view: Option<view::View>,
    pub file: File,
    pub procs: Option<File>,
    pub command: Command,
}

impl Image {
    pub(super) fn restricted(
        path: &Path,
        sha: &str,
        boundary: &boundary::Boundary,
        name: &str,
        policy: &Policy,
    ) -> Result<Self> {
        let procs = fs::OpenOptions::new()
            .write(true)
            .open(boundary.leaf.join("cgroup.procs"))?;
        let mut image = Self::pinned(path, sha, Some(procs))?;
        image.view = Some(view::View::new(&boundary.root, &image.file, name, policy)?);
        Ok(image)
    }

    #[cfg(test)]
    pub fn open(path: &Path, sha: &str, procs: Option<File>) -> Result<Self> {
        Self::pinned(path, sha, procs)
    }

    fn pinned(path: &Path, sha: &str, procs: Option<File>) -> Result<Self> {
        let file = File::open(path)?;
        let fd = format!("/proc/self/fd/{}", file.as_raw_fd());
        ensure(file.metadata()?.is_file() && file_sha256(Path::new(&fd))? == sha)?;
        let mut command = Command::new(fd);
        command
            .env_clear()
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(Self {
            view: None,
            file,
            procs,
            command,
        })
    }

    pub fn run(
        self,
        host: &mut impl Progress,
        watch: &Watch,
        budget: Budget,
        streams: &mut Streams,
    ) -> Result<()> {
        self.run_with_barrier(host, watch, budget, streams, |_, _| Ok(()))
    }

    // Only the Rust pipe test synchronizes its writer here. The observer
    // always goes directly from the durable Started to the ordinary wait.
    pub(in crate::experiment) fn run_with_barrier(
        mut self,
        host: &mut impl Progress,
        watch: &Watch,
        budget: Budget,
        streams: &mut Streams,
        barrier: impl FnOnce(u32, &mut Streams) -> Result<()>,
    ) -> Result<()> {
        let balance = budget.balance(&host.row()?.step()?.before);
        let (mut child, released) = host.spawn(|host| {
            confine(&mut self.command, resources(balance.writable))?;
            let (socket, peer) = UnixStream::pair()?;
            let timeout = Some(Duration::from_micros(balance.wall_us));
            socket.set_read_timeout(timeout)?;
            peer.set_read_timeout(timeout)?;
            gate(&mut self.command, self.procs, peer);

            match self.view {
                Some(view) => view.install(&mut self.command),
                #[cfg(test)]
                None => {}
                #[cfg(not(test))]
                None => return Err(io::Error::from_raw_os_error(libc::EPERM)),
            }

            std::thread::scope(|scope| {
                let controller = std::thread::Builder::new().spawn_scoped(scope, || {
                    let result = release(host, watch, budget, &socket);
                    let _ = socket.shutdown(Shutdown::Write);
                    result
                })?;
                let child = self.command.spawn();
                drop(self.command);
                let released = controller.join().unwrap_or(Err(Error::Lost));
                child.map(|child| (child, released))
            })
        })?;
        let verified = released.and_then(|()| confirm(host, &mut child, &self.file));
        let may_be_traced = verified.is_err();
        let fixture = host.trace();
        let attached = verified.and_then(|()| streams.attach(&mut child).map_err(Error::from));
        let capture = CaptureStart::new(streams);
        let result = attached.and_then(|()| {
            host.started()?;
            barrier(child.id(), streams)?;
            wait(&mut child, streams, watch, host)
        });

        if result.is_err() {
            watch.halt(Stop::Io);
            // Only the still-owned, unreaped Child can authorize this fallback.
            if may_be_traced || child.try_wait()?.is_none() {
                let _ = child.kill();
            }
        }

        let status = if may_be_traced {
            reap_tracee(child)?
        } else {
            child.wait()?
        };

        let cleanup = Instant::now();
        let step = host.row()?.step()?;
        step.reaped = match (status.code(), status.signal()) {
            (Some(code), None) => Some(Exit::Code(code)),
            (None, Some(signal)) => Some(Exit::Signal(signal)),
            _ => return Err(Error::Damaged),
        };
        capture.drain(host.row()?, fixture, streams, Duration::from_secs(1))?;
        host.row()?.step()?.cleanup_us = cleanup.elapsed().as_micros() as u64;

        if fixture == Trace::Legacy && streams.truncated() {
            watch.halt(Stop::Output);
        }

        result
    }
}

// A failed release save can leave the exec trap pending. Child::try_wait
// would cache that stop as the final status. Wait only for this unreaped
// child and consume any trace stops on the way to its terminal status.
fn reap_tracee(child: Child) -> Result<ExitStatus> {
    use rustix::process::{WaitOptions, waitpid};

    let pid = Pid::from_raw(child.id() as i32).ok_or(Error::Damaged)?;

    loop {
        match waitpid(Some(pid), WaitOptions::empty()) {
            Ok(Some((_, status))) if status.exited() || status.signaled() => {
                return Ok(ExitStatus::from_raw(status.as_raw()));
            }
            Ok(Some(_)) | Err(rustix::io::Errno::INTR) => {}
            Ok(None) => return Err(Error::Lost),
            Err(error) => return Err(io::Error::from(error).into()),
        }
    }
}

fn gate(command: &mut Command, procs: Option<File>, peer: UnixStream) {
    let parent = getpid();

    let setup = move || {
        set_parent_process_death_signal(Some(Signal::KILL))?;

        if getppid() != Some(parent) {
            return Err(io::Error::from_raw_os_error(libc::ECHILD));
        }

        if let Some(file) = &procs
            && rustix::io::write(file, b"0")? != 1
        {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        let pid = getpid().as_raw_nonzero().get().to_le_bytes();
        let mut reply = [0];

        if rustix::io::write(&peer, &pid)? != pid.len()
            || rustix::io::read(&peer, &mut reply[..])? != 1
            || reply != *b"+"
        {
            return Err(io::Error::from_raw_os_error(libc::ECANCELED));
        }

        // SAFETY: TRACEME only asks our parent to witness our own next exec.
        // No pointers are dereferenced. Failure cannot enter the image.
        if unsafe { libc::ptrace(libc::PTRACE_TRACEME, 0, 0usize, 0usize) } != 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(())
    };

    // SAFETY: Only raw system calls and stack bytes in this post-fork
    // closure. All descriptors were opened before fork and are CLOEXEC.
    unsafe { command.pre_exec(setup) };
}

fn release(
    host: &mut impl Progress,
    watch: &Watch,
    budget: Budget,
    mut socket: &UnixStream,
) -> Result<()> {
    let mut bytes = [0; 4];
    socket.read_exact(&mut bytes)?;
    let pid = i32::from_le_bytes(bytes);
    ensure(pid > 0)?;
    host.row()?.step()?.spawned = Some(pid);
    // No release request is outstanding while a write can fail.
    host.persist()?;
    let reading = watch.release(pid, socket.try_clone()?, &host.row()?.step()?.before)?;
    let step = host.row()?.step()?;
    step.left = Some(budget.balance(&reading));
    step.released = Some(reading);
    host.persist()
}

fn confirm(host: &mut impl Progress, child: &mut Child, image: &File) -> Result<()> {
    use std::os::unix::fs::MetadataExt;

    let group = child.id() as i32;
    let pid = Pid::from_raw(group).ok_or(Error::Damaged)?;
    let state = waitid(
        WaitId::Pid(pid),
        WaitIdOptions::STOPPED | WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )
    .map_err(io::Error::from)?
    .ok_or(Error::Lost)?;
    ensure(state.trapping_signal() == Some(libc::SIGTRAP))?;
    let stopped = waitid(
        WaitId::Pid(pid),
        WaitIdOptions::STOPPED | WaitIdOptions::NOHANG,
    )
    .map_err(io::Error::from)?
    .ok_or(Error::Lost)?;
    ensure(stopped.trapping_signal() == Some(libc::SIGTRAP))?;
    let exe = PathBuf::from(format!("/proc/{group}/exe"));
    let reached = fs::metadata(&exe)?;
    let expected = image.metadata()?;
    let sha = file_sha256(&exe)?;
    let step = host.row()?.step()?;
    ensure(
        step.spawned == Some(group)
            && reached.dev() == expected.dev()
            && reached.ino() == expected.ino()
            && step.staged_sha256 == sha,
    )?;
    step.executed_sha256 = Some(sha);
    host.persist()?;

    // SAFETY: the tracee is our own, still-stopped, unreaped child. DETACH
    // takes no memory address and resumes with no injected signal.
    if unsafe { libc::ptrace(libc::PTRACE_DETACH, group, 0usize, 0usize) } != 0 {
        return Err(io::Error::last_os_error().into());
    }

    Ok(())
}

fn wait(
    child: &mut Child,
    streams: &mut Streams,
    watch: &Watch,
    host: &mut impl Progress,
) -> Result<()> {
    while child.try_wait()?.is_none() {
        streams.pump()?;

        if !streams.stdout.bytes.is_empty() {
            host.observed(&streams.stdout.bytes)?;
        }

        if streams.truncated() && host.row()?.output_request.is_none() {
            stop_for_output(host, watch)?;
        }

        if watch.stopped.load(Ordering::Acquire) {
            let _ = child.kill();
            break;
        }

        std::thread::park_timeout(Duration::from_millis(1));
    }

    Ok(())
}

fn stop_for_output(host: &mut impl Progress, watch: &Watch) -> Result<()> {
    if host.trace() == Trace::Legacy {
        watch.halt(Stop::Output);
        return Ok(());
    }

    let request = watch.output()?;
    let sent = request.sent;
    host.row()?.output_request = Some(request);
    host.persist()?;
    ensure(sent)
}
