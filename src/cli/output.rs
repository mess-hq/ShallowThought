//! An interrupted observer can still explain how to reattach when its
//! reader is ready. Never wait for an unread pipe or terminal to drain.

use std::ffi::OsString;
use std::io::{self, StdoutLock, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{FileType, fstat};

use super::Version;

struct Output<'a, 's> {
    stream: &'a mut StdoutLock<'s>,
    cancel: &'a AtomicBool,
    observing: &'a AtomicBool,
}

impl Write for Output<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.observing.load(Ordering::Relaxed) || !self.cancel.load(Ordering::SeqCst) {
            return self.stream.write(bytes);
        }

        if bytes.is_empty() {
            return Ok(0);
        }

        // Only a pipe guarantees space for an atomic PIPE_BUF write.
        // Bypass the line buffer so it cannot combine several writes.
        let pipe = FileType::from_raw_mode(fstat(&self.stream)?.st_mode) == FileType::Fifo;
        let count = bytes.len().min(if pipe { libc::PIPE_BUF } else { 1 });

        // The signal has already arrived. Don't block trying to print
        // the detach notice or change flags on any inherited descriptor.
        let mut fds = [PollFd::new(&self.stream, PollFlags::OUT)];

        if poll(&mut fds, Some(&Timespec::default()))? == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }

        Ok(rustix::io::write(&self.stream, &bytes[..count])?)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Like [`super::run_with_cancel`] for the executable's signal handlers.
/// Only a passive observation write can be interrupted without cleanup.
pub fn run_with_signals<I, T>(
    args: I,
    version: &Version,
    stream: &mut StdoutLock<'_>,
    err: &mut impl Write,
    cancel: &AtomicBool,
    observing: &AtomicBool,
) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let mut out = Output {
        stream,
        cancel,
        observing,
    };
    super::dispatch(args, version, &mut out, err, cancel, observing)
}
