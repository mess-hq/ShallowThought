//! A slow consumer may keep a pipe open indefinitely. A blocking write
//! would then keep an observer alive even after the user interrupted it.

use std::io::{self, StdoutLock, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{FileType, fstat};

struct Output<'a> {
    stream: StdoutLock<'static>,
    pipe: bool,
    cancel: &'a AtomicBool,
}

impl Write for Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.pipe || bytes.is_empty() {
            return self.stream.write(bytes);
        }

        // Changing O_NONBLOCK here would also change inherited copies
        // of the descriptor. Check between atomic pipe writes instead.
        let timeout = Timespec {
            tv_sec: 0,
            tv_nsec: 100_000_000,
        };
        let mut fds = [PollFd::new(&self.stream, PollFlags::OUT)];

        while poll(&mut fds, Some(&timeout))? == 0 {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
        }

        // Bypass the line buffer so it cannot combine several ready writes
        // into a single, larger blocking write.
        let count = bytes.len().min(libc::PIPE_BUF);
        Ok(rustix::io::write(&self.stream, &bytes[..count])?)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Lock the executable's stdout and make waits on a full pipe interruptible.
pub fn stdout(cancel: &AtomicBool) -> impl Write + '_ {
    let stream = io::stdout().lock();
    let pipe = fstat(&stream).is_ok_and(|s| FileType::from_raw_mode(s.st_mode) == FileType::Fifo);

    Output {
        stream,
        pipe,
        cancel,
    }
}
