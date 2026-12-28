//! Two independent sockets. The journal owner gets the dispatch command.
//! The child gets its own gate directly from the watchdog. Its stdin pipe
//! has a single writer, the owner, so EOF still witnesses owner loss.

mod child;
mod tests;

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::Child;

use rustix::io::Errno;
use rustix::net::{SendFlags, send};
use rustix::process::{WaitOptions, wait};

use super::*;

const OWNER: &str =
    "experiment::process::isolated::tests::exchange::recovery::probe::linux::process::child::owner";
const TIMEOUT: Duration = Duration::from_micros(WALL_US);

pub(super) struct Gates {
    owner: UnixStream,
    fixture: UnixStream,
}

impl Gates {
    pub fn send(&self, action: Action) -> io::Result<()> {
        let (socket, byte) = match action {
            Action::Dispatch => (&self.owner, b'L'),
            Action::Release(_) => (&self.fixture, b'+'),
            Action::Memory(_) => (&self.fixture, b'M'),
            Action::Finish(_) => (&self.fixture, b'D'),
            Action::Cancel => return Err(io::Error::other("cancelled")),
        };

        if send(socket, &[byte], SendFlags::DONTWAIT | SendFlags::NOSIGNAL)? != 1 {
            return Err(io::Error::other("gate closed"));
        }

        Ok(())
    }

    pub fn close(&self) {
        let _ = self.fixture.shutdown(Shutdown::Write);
        let _ = self.owner.shutdown(Shutdown::Write);
    }
}

pub(super) struct Owner {
    child: Child,
    pipe: UnixStream,
    witness: UnixStream,
    received: u64,
    waited: bool,
}

impl Owner {
    pub fn spawn(dir: &Path, leaf: Option<&Path>, ticket: &Ticket) -> io::Result<Self> {
        journal::create(dir).map_err(io::Error::other)?;
        let (pipe, peer) = UnixStream::pair()?;
        let (witness, gate) = UnixStream::pair()?;
        pipe.set_read_timeout(Some(TIMEOUT))?;
        pipe.set_write_timeout(Some(TIMEOUT))?;
        witness.set_read_timeout(Some(TIMEOUT))?;
        let mut command = helper(OWNER)?;

        if let Some(leaf) = leaf {
            command.env("LOSS_LEAF", leaf);
        }

        let child = command
            .current_dir(dir)
            .env("LOSS_TICKET", serde_json::to_string(ticket)?)
            .stdin(Stdio::from(OwnedFd::from(peer)))
            .stdout(Stdio::piped())
            .stderr(Stdio::from(OwnedFd::from(gate)))
            .spawn()?;
        Ok(Self {
            child,
            pipe,
            witness,
            received: 0,
            waited: false,
        })
    }

    pub fn gates(&self) -> io::Result<Gates> {
        Ok(Gates {
            owner: self.pipe.try_clone()?,
            fixture: self.witness.try_clone()?,
        })
    }

    pub fn spawned(&mut self) -> io::Result<i32> {
        expect(&mut self.pipe, b'P')?;
        let group = self.number()?;

        if group <= 0 {
            return Err(io::Error::other("bad group"));
        }

        Ok(group)
    }

    pub fn witness(&mut self, expected: &[u8]) -> io::Result<()> {
        let mut bytes = Vec::new();
        (&self.witness)
            .take(expected.len() as u64)
            .read_to_end(&mut bytes)?;
        self.received += bytes.len() as u64;

        if bytes != expected {
            return Err(io::Error::other("unexpected workload reply"));
        }

        Ok(())
    }

    pub fn checkpoint(&mut self) -> io::Result<bool> {
        self.witness(b"R")?;
        self.pipe.write_all(b"C")?;
        let mut reply = [0];
        self.pipe.read_exact(&mut reply)?;

        match reply {
            [b'B'] => Ok(true),
            [b'I'] => Ok(false),
            _ => Err(io::Error::other("unknown checkpoint")),
        }
    }

    pub fn close_pipe(&mut self) -> io::Result<()> {
        self.pipe.write_all(b"F")
    }

    pub fn completion(&mut self, log: &Log) -> io::Result<()> {
        expect(&mut self.pipe, b'E')?;
        let group = self.number()?;
        let status = std::process::ExitStatus::from_raw(self.number()?);
        let exit = exit(status.code(), status.signal())?;
        log.record(Event::Reaped { group, exit });
        let status = self.wait()?;
        log.record(Event::OwnerExited(status));

        if exit != Exit::Code(0) || status != Exit::Code(0) {
            return Err(io::Error::other("control failed"));
        }

        Ok(())
    }

    pub fn stop(&mut self) -> io::Result<Exit> {
        if self.child.try_wait()?.is_none() {
            self.child.kill()?;
        }

        self.wait()
    }

    pub fn abort(&mut self, log: &Log) -> io::Result<()> {
        if !self.waited {
            log.record(Event::OwnerExited(self.stop()?));
        }

        Ok(())
    }

    pub fn output(&mut self) -> io::Result<Event> {
        // Both test harnesses share stdout. Count the aggregate against
        // one stream ceiling. Stderr includes the entire witness protocol.
        let stdout = self
            .child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing stdout"))?;
        let stdout_bytes = count(stdout)?;
        let extra = count(&mut self.witness)?;
        Ok(Event::Output {
            stdout_bytes,
            stderr_bytes: self.received + extra,
        })
    }

    fn number(&mut self) -> io::Result<i32> {
        let mut bytes = [0; 4];
        self.pipe.read_exact(&mut bytes)?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn wait(&mut self) -> io::Result<Exit> {
        let start = Instant::now();

        while start.elapsed() < TIMEOUT {
            if let Some(status) = self.child.try_wait()? {
                self.waited = true;
                return exit(status.code(), status.signal());
            }

            std::thread::sleep(Duration::from_millis(1));
        }

        Err(io::Error::other("unconfirmed owner exit"))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn count(stream: impl Read) -> io::Result<u64> {
    io::copy(&mut stream.take(OUTPUT + 1), &mut io::sink())
}

fn helper(test: &str) -> io::Result<Command> {
    let mut cmd = Command::new("/proc/self/exe");
    cmd.args(["--exact", test, "--ignored", "--nocapture"])
        .env_clear();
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

fn exit(code: Option<i32>, signal: Option<i32>) -> io::Result<Exit> {
    match (code, signal) {
        (Some(code), None) => Ok(Exit::Code(code)),
        (None, Some(signal)) => Ok(Exit::Signal(signal)),
        _ => Err(io::Error::other("unknown exit")),
    }
}

// Only in the dedicated subreaper. Also account for any spawn that the
// owner did not have time to identify. No saved number authorizes a signal.
pub(super) fn reap(log: &Log) -> io::Result<()> {
    reap_all(|group, exit| log.record(Event::Reaped { group, exit }))?;
    log.record(Event::NoChildren);
    Ok(())
}

pub(in super::super) fn reap_all(mut record: impl FnMut(i32, Exit)) -> io::Result<()> {
    let start = Instant::now();

    while start.elapsed() < TIMEOUT {
        match wait(WaitOptions::NOHANG) {
            Ok(Some((pid, status))) => record(
                pid.as_raw_nonzero().get(),
                exit(status.exit_status(), status.terminating_signal())?,
            ),
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(Errno::INTR) => continue,
            Err(Errno::CHILD) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }

    Err(io::Error::other("unconfirmed reaping"))
}
