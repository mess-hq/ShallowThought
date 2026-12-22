//! Whole lines from a terminal left in its normal editing mode. Nothing here
//! interprets text. A caller sees a complete line or learns why there is none.

use std::io::{self, IsTerminal};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::termios::{LocalModes, QueueSelector, tcflush, tcgetattr};

/// The longest line accepted, without its line ending. It matches the limit
/// on a question.
pub(in crate::experiment) const LINE_LIMIT: usize = 4096;

// How soon a signal is noticed when the platform restarts the wait.
const TICK: Duration = Duration::from_millis(50);

/// What arrived within one bounded wait.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::experiment) enum Event {
    Idle,
    Line(String),
    /// A complete line that cannot be used. All of it has been consumed.
    Refused(&'static str),
    /// End of input or an interruption. An unfinished line is dropped.
    Closed,
}

/// The result of one read from a [`Source`].
pub(in crate::experiment) enum Chunk {
    Idle,
    Bytes(usize),
    Closed,
}

/// Where bytes come from. Tests supply their own.
pub(in crate::experiment) trait Source {
    fn read(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Chunk>;

    /// Drops input that has arrived but has not been read. Returns whether a
    /// complete line was among it.
    fn discard(&mut self) -> io::Result<bool>;

    /// The length at which this device may have cut a line without saying so.
    fn cut(&self) -> Option<usize> {
        None
    }
}

pub(in crate::experiment) struct Input<S> {
    source: S,
    pending: Vec<u8>,
    overlong: bool,
}

impl<S: Source> Input<S> {
    pub fn new(source: S) -> Self {
        Self {
            source,
            pending: Vec::new(),
            overlong: false,
        }
    }

    pub fn next(&mut self, wait: Duration, cancel: &AtomicBool) -> io::Result<Event> {
        let until = Instant::now() + wait;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(Event::Closed);
            }

            if let Some(event) = self.line() {
                return Ok(event);
            }

            let left = until.saturating_duration_since(Instant::now());

            if left.is_zero() {
                return Ok(Event::Idle);
            }

            // Leave room for the delimiter even on a full terminal line.
            let mut buf = [0; LINE_LIMIT + 1];
            match self.source.read(&mut buf, left.min(TICK))? {
                Chunk::Idle => {}
                Chunk::Bytes(n) => self.pending.extend_from_slice(&buf[..n]),
                Chunk::Closed => return Ok(Event::Closed),
            }
        }
    }

    /// Forgets everything typed before now, so that it cannot answer a
    /// prompt which has not been shown yet.
    pub fn discard(&mut self) -> io::Result<bool> {
        let line = self.pending.contains(&b'\n');
        self.pending.clear();
        self.overlong = false;
        Ok(self.source.discard()? || line)
    }

    // Decode only a complete line. A character can span two reads.
    fn line(&mut self) -> Option<Event> {
        let Some(end) = self.pending.iter().position(|&b| b == b'\n') else {
            if self.pending.len() > LINE_LIMIT {
                self.overlong = true;
                self.pending.clear();
            }

            return None;
        };
        let line: Vec<u8> = self.pending.drain(..=end).take(end).collect();

        if std::mem::take(&mut self.overlong) || line.len() > LINE_LIMIT {
            return Some(Event::Refused(
                "That line is longer than 4,096 bytes. None of it was used.",
            ));
        }

        if self.source.cut() == Some(line.len()) {
            return Some(Event::Refused(
                "That line filled the terminal's own limit and may be incomplete. None of it was used. Put long text in a TOML file and use /open.",
            ));
        }

        Some(String::from_utf8(line).map_or(
            Event::Refused("That line is not valid UTF-8. None of it was used."),
            Event::Line,
        ))
    }
}

impl Input<Stdin> {
    pub fn stdin() -> Self {
        Self::new(Stdin(io::stdin()))
    }
}

/// Standard input, read only when it is a terminal. Redirected input belongs
/// to the caller's script and stays untouched.
pub(in crate::experiment) struct Stdin(io::Stdin);

impl Source for Stdin {
    fn read(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Chunk> {
        if !self.0.is_terminal() {
            thread::sleep(wait);
            return Ok(Chunk::Idle);
        }

        let wait = Timespec::try_from(wait).map_err(io::Error::other)?;
        let mut fds = [PollFd::new(&self.0, PollFlags::IN)];

        match poll(&mut fds, Some(&wait)) {
            Ok(0) | Err(Errno::INTR) => return Ok(Chunk::Idle),
            Ok(_) => {}
            Err(e) => return Err(e.into()),
        }

        match rustix::io::read(&self.0, &mut *buf) {
            // A terminal that went away reports an I/O error on Linux.
            Ok(0) | Err(Errno::IO) => Ok(Chunk::Closed),
            // Canonical input delivers one record per read. Ctrl-D can
            // finish a record without a newline. Never join that text to
            // the next command. Other sources can split a line anywhere.
            Ok(n)
                if !buf[..n].ends_with(b"\n")
                    && tcgetattr(&self.0)?.local_modes.contains(LocalModes::ICANON) =>
            {
                Ok(Chunk::Closed)
            }
            Ok(n) => Ok(Chunk::Bytes(n)),
            Err(Errno::INTR) => Ok(Chunk::Idle),
            Err(e) => Err(e.into()),
        }
    }

    fn discard(&mut self) -> io::Result<bool> {
        if !self.0.is_terminal() {
            return Ok(false);
        }

        let mut fds = [PollFd::new(&self.0, PollFlags::IN)];
        let waiting = matches!(poll(&mut fds, Some(&Timespec::default())), Ok(n) if n > 0);

        // This also drops a line still being typed, which poll cannot see.
        match tcflush(&self.0, QueueSelector::IFlush) {
            // The next read reports a terminal that has gone away.
            Ok(()) | Err(Errno::IO) => Ok(waiting),
            Err(e) => Err(e.into()),
        }
    }

    // Measured without the newline. Linux drops what follows and still
    // delivers the line. macOS refuses the newline until something is erased.
    fn cut(&self) -> Option<usize> {
        Some(if cfg!(target_os = "macos") {
            1023
        } else {
            4095
        })
    }
}

#[cfg(test)]
pub(in crate::experiment) mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// Each entry is one read, however the bytes fall across lines.
    pub(in crate::experiment) struct Script(pub VecDeque<Vec<u8>>);

    impl Source for Script {
        fn read(&mut self, buf: &mut [u8], _: Duration) -> io::Result<Chunk> {
            let Some(mut chunk) = self.0.pop_front() else {
                return Ok(Chunk::Closed);
            };
            let rest = chunk.split_off(chunk.len().min(buf.len()));
            buf[..chunk.len()].copy_from_slice(&chunk);

            if !rest.is_empty() {
                self.0.push_front(rest);
            }

            Ok(Chunk::Bytes(chunk.len()))
        }

        fn discard(&mut self) -> io::Result<bool> {
            Ok(false)
        }
    }

    fn events(chunks: &[&[u8]]) -> Vec<Event> {
        let cancel = AtomicBool::new(false);
        let mut input = Input::new(Script(chunks.iter().map(|c| c.to_vec()).collect()));
        let mut events = Vec::new();
        loop {
            match input.next(Duration::from_secs(5), &cancel).unwrap() {
                Event::Closed => return events,
                event => events.push(event),
            }
        }
    }

    fn line(text: &str) -> Event {
        Event::Line(text.into())
    }

    #[test]
    fn a_line_may_span_reads_and_one_read_may_hold_several_lines() {
        let long = "word ".repeat(60);
        let bytes = format!("{long}\n");
        assert!(bytes.len() > 128);
        let pieces: Vec<&[u8]> = bytes.as_bytes().chunks(7).collect();
        assert_eq!(events(&pieces), [line(&long)]);
        assert_eq!(
            events(&[b"one\n\ntw", b"o\n"]),
            [line("one"), line(""), line("two")]
        );
        // Every byte of these characters arrives alone.
        let text = "é界🦀";
        let bytes = format!("{text}\n");
        let pieces: Vec<&[u8]> = bytes.as_bytes().chunks(1).collect();
        assert_eq!(events(&pieces), [line(text)]);
    }

    #[test]
    fn the_limit_is_exact_and_an_overlong_line_is_consumed_as_one_unit() {
        let exact = "x".repeat(LINE_LIMIT);
        assert_eq!(events(&[format!("{exact}\n").as_bytes()]), [line(&exact)]);

        for extra in [1, 5000] {
            let long = "x".repeat(LINE_LIMIT + extra);
            let seen = events(&[format!("{long}q\nnext\n").as_bytes()]);
            assert!(
                matches!(&seen[..], [Event::Refused(why), next] if why.contains("4,096") && *next == line("next")),
                "{seen:?}"
            );
        }
    }

    #[test]
    fn invalid_text_and_unfinished_lines_are_never_delivered() {
        let seen = events(&[b"bad \xff\ngood\n"]);
        assert!(
            matches!(&seen[..], [Event::Refused(why), good] if why.contains("UTF-8") && *good == line("good"))
        );
        assert!(events(&[b"run-", b"partial"]).is_empty());
        let mut input = Input::new(Script([b"typed\n".to_vec()].into()));
        let interrupted = AtomicBool::new(true);
        assert_eq!(
            input.next(Duration::from_secs(5), &interrupted).unwrap(),
            Event::Closed
        );
    }

    #[test]
    fn a_line_the_device_may_have_cut_is_refused() {
        struct Short(Script);

        impl Source for Short {
            fn read(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Chunk> {
                self.0.read(buf, wait)
            }

            fn discard(&mut self) -> io::Result<bool> {
                self.0.discard()
            }

            fn cut(&self) -> Option<usize> {
                Some(8)
            }
        }

        let mut input = Input::new(Short(Script([b"12345678\n1234567\n".to_vec()].into())));
        let cancel = AtomicBool::new(false);
        let mut next = || input.next(Duration::from_secs(5), &cancel).unwrap();
        assert!(matches!(next(), Event::Refused(why) if why.contains("incomplete")));
        assert_eq!(next(), line("1234567"));
    }

    #[test]
    fn discarding_reports_a_waiting_line_but_not_a_partial_one() {
        let cancel = AtomicBool::new(false);
        let mut input = Input::new(Script(
            [b"first\nsecond\n".to_vec(), b"y\nrest".to_vec()].into(),
        ));
        let next = |input: &mut Input<Script>| input.next(Duration::from_secs(5), &cancel);
        assert_eq!(next(&mut input).unwrap(), line("first"));
        assert!(input.discard().unwrap());
        assert_eq!(next(&mut input).unwrap(), line("y"));
        assert!(!input.discard().unwrap());
    }
}
