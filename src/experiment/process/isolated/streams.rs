//! Bounded capture of raw output. A stream keeps its prefix up to the cap and
//! remembers whether anything was lost. Bytes are never decoded.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use super::super::nonblocking;
use crate::experiment::execution::Limits;

/// Bytes taken from one stream before the caller looks at its limits again.
const TURN: usize = 256 * 1024;

pub(super) struct Stream {
    pub bytes: Vec<u8>,
    pub truncated: bool,
    /// Observed overage only. Unread pipe bytes are never inferred.
    pub discarded: u64,
    cap: usize,
    pipe: Option<File>,
}

impl Stream {
    fn new(cap: u64) -> Self {
        Self {
            bytes: vec![],
            truncated: false,
            discarded: 0,
            cap: usize::try_from(cap).unwrap_or(usize::MAX),
            pipe: None,
        }
    }

    pub fn attach(&mut self, pipe: Option<impl Into<OwnedFd>>) -> io::Result<()> {
        let pipe = pipe.map(|pipe| File::from(pipe.into()));
        self.pipe = Some(nonblocking(pipe)?);
        Ok(())
    }

    /// Take what is available now. The pipe is dropped at its end.
    fn pump(&mut self) -> io::Result<()> {
        let mut chunk = [0; 8192];
        let mut taken = 0;

        while let Some(pipe) = &mut self.pipe {
            let count = match pipe.read(&mut chunk) {
                Ok(0) => {
                    self.pipe = None;
                    break;
                }
                Ok(count) => count,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };

            let kept = count.min(self.cap - self.bytes.len());
            self.bytes.extend_from_slice(&chunk[..kept]);
            self.truncated |= kept < count;
            self.discarded = self.discarded.saturating_add((count - kept) as u64);
            taken += count;

            if taken >= TURN {
                break;
            }
        }

        Ok(())
    }
}

/// Both streams of a phase. A build appends its second launch to its first.
pub(super) struct Streams {
    pub stdout: Stream,
    pub stderr: Stream,
}

impl Streams {
    pub fn new(limits: &Limits) -> Self {
        Self::capped(limits.stdout_bytes.get(), limits.stderr_bytes.get())
    }

    pub fn capped(stdout: u64, stderr: u64) -> Self {
        Self {
            stdout: Stream::new(stdout),
            stderr: Stream::new(stderr),
        }
    }

    pub fn attach(&mut self, child: &mut Child) -> io::Result<()> {
        self.stdout.attach(child.stdout.take())?;
        self.stderr.attach(child.stderr.take())
    }

    /// Inspect immediately after attachment, before a pump can consume EOF.
    pub fn both_attached(&self) -> bool {
        self.stdout.pipe.is_some() && self.stderr.pipe.is_some()
    }

    pub fn pump(&mut self) -> io::Result<()> {
        self.stdout.pump()?;
        self.stderr.pump()
    }

    pub fn truncated(&self) -> bool {
        self.stdout.truncated || self.stderr.truncated
    }

    /// Where both streams stand before a launch.
    pub fn mark(&self) -> (usize, usize) {
        (self.stdout.bytes.len(), self.stderr.bytes.len())
    }

    /// Take back what a launch wrote that never reached its program. Returns
    /// what it said on stderr, unless its end is missing. Earlier launches had
    /// lost nothing, or this one would not have followed.
    #[cfg(test)]
    pub fn rewind(&mut self, (stdout, stderr): (usize, usize)) -> Option<Vec<u8>> {
        self.stdout.bytes.truncate(stdout);
        self.stdout.truncated = false;
        self.stdout.discarded = 0;
        self.stderr.discarded = 0;
        let said = self.stderr.bytes.split_off(stderr);
        let cut = std::mem::take(&mut self.stderr.truncated);
        (!cut).then_some(said)
    }

    /// Reach the end of both streams once every owned process is gone. A pipe
    /// that stays open has a holder this runner cannot account for.
    pub fn close(&mut self, grace: Duration) -> io::Result<()> {
        let until = Instant::now() + grace;

        loop {
            self.pump()?;

            if self.stdout.pipe.is_none() && self.stderr.pipe.is_none() {
                return Ok(());
            }

            if Instant::now() >= until {
                return Err(io::Error::other("an output stream is still held open"));
            }

            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Give up on streams whose writer is unknown. Anything unread is lost.
    #[cfg(test)]
    pub fn abandon(&mut self) {
        for stream in [&mut self.stdout, &mut self.stderr] {
            stream.truncated |= stream.pipe.take().is_some();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn capture(cap: u64) -> (Streams, io::PipeWriter, io::PipeWriter) {
        let (out, stdout) = io::pipe().unwrap();
        let (err, stderr) = io::pipe().unwrap();
        let mut streams = Streams::capped(cap, cap);
        streams.stdout.attach(Some(out)).unwrap();
        streams.stderr.attach(Some(err)).unwrap();
        (streams, stdout, stderr)
    }

    #[test]
    fn a_full_stream_is_complete_and_one_more_byte_is_not() {
        for (written, truncated) in [(4, false), (5, true)] {
            let (mut streams, mut stdout, stderr) = capture(4);
            stdout.write_all(&vec![0xff; written]).unwrap();
            drop((stdout, stderr));
            // Another test's child holds a copy between its fork and exec.
            streams.close(Duration::from_secs(10)).unwrap();
            assert_eq!(streams.stdout.bytes, [0xff; 4]);
            assert_eq!(streams.truncated(), truncated);
        }
    }

    #[test]
    fn a_stream_somebody_still_holds_is_never_called_complete() {
        let (mut streams, mut stdout, stderr) = capture(64);
        stdout.write_all(b"prefix").unwrap();
        drop(stderr);
        let error = streams.close(Duration::from_millis(20)).unwrap_err();
        assert!(error.to_string().contains("held open"), "{error}");
        streams.abandon();
        assert_eq!(streams.stdout.bytes, b"prefix");
        assert!(streams.stdout.truncated && !streams.stderr.truncated);
    }
}
