//! The service owns the child through the last wait. Constructing this
//! adapter starts nothing. Only a committed intent can reach dispatch.

use std::net::Shutdown;
use std::process::Child;

use super::*;
use crate::experiment::controls::Request;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Purpose {
    Qualification,
    Experiment { window_ms: u64 },
    Poll,
    Cumulative,
    Observation,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    pub candidate: Candidate,
    pub claim: String,
    pub issued_ms: u64,
    pub issued_tick: u64,
    pub purpose: Purpose,
}

impl Start {
    pub fn phases(&self) -> usize {
        match self.purpose {
            Purpose::Experiment { .. } => 2,
            Purpose::Poll => 3,
            Purpose::Qualification | Purpose::Cumulative | Purpose::Observation => 18,
        }
    }

    pub fn window_ms(&self) -> u64 {
        match self.purpose {
            Purpose::Experiment { window_ms } => window_ms,
            Purpose::Poll => 300_000,
            _ => self.candidate.policy.outer_ms,
        }
    }

    pub fn origin(&self) -> policy::Origin {
        policy::Origin {
            issued_ms: self.issued_ms,
            issued_tick: self.issued_tick,
        }
    }

    pub fn since(&self) -> Result<u64> {
        let since = self.origin().elapsed()?;
        let window = self.window_ms();
        ensure((1..=self.candidate.policy.outer_ms).contains(&window) && since < window * 1000)?;
        Ok(since)
    }

    pub fn policy(&self) -> Policy {
        if self.purpose == Purpose::Cumulative {
            observation::lowered()
        } else {
            self.candidate.policy.clone()
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Phase {
    pub attempt: String,
    pub source: String,
    pub input: Option<String>,
    pub artifact: Option<String>,
    pub payload: String,
}

#[derive(Serialize, Deserialize)]
pub(super) enum Reply {
    Progress(Row),
    Result(Row),
    Disposed(String),
}

pub(in crate::experiment) fn runner<'a>(
    home: &Path,
    claim: &str,
    selection: &Selection,
    origin: policy::Origin,
    window_ms: u64,
    cancel: &'a AtomicBool,
) -> Result<Box<dyn Runner + 'a>> {
    let (purpose, suffix) = if let Some(suffix) = claim.strip_prefix("experiment-poll-") {
        ensure(window_ms == 300_000)?;
        (Purpose::Poll, suffix)
    } else if let Some(suffix) = claim.strip_prefix("experiment-") {
        ensure((1..=WINDOW_MS).contains(&window_ms))?;
        (Purpose::Experiment { window_ms }, suffix)
    } else {
        ensure(window_ms == WINDOW_MS)?;
        (
            Purpose::Qualification,
            claim.strip_prefix("qualification-").ok_or(Error::Lost)?,
        )
    };

    ensure(suffix.len() == 32 && suffix.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let start = Start {
        candidate: selection.candidate.clone(),
        claim: claim.into(),
        issued_ms: origin.issued_ms,
        issued_tick: origin.issued_tick,
        purpose,
    };
    Ok(Box::new(Driver::new(workspace::lab(home)?, start, cancel)))
}

pub(super) struct Driver<'a> {
    lab: PathBuf,
    start: Start,
    guard: Option<(UnixStream, Child)>,
    cancel: &'a AtomicBool,
    next: usize,
}

impl<'a> Driver<'a> {
    pub fn new(lab: PathBuf, start: Start, cancel: &'a AtomicBool) -> Self {
        Self {
            lab,
            start,
            guard: None,
            cancel,
            next: 0,
        }
    }

    fn connect(&mut self) -> Result<()> {
        let dir = self.lab.join(&self.start.claim);
        let guard = workspace::open_guard(&dir, |dir| {
            channel::reserve(dir, "start.json", &self.start)?;
            channel::spawn(dir, true)
        })?;
        self.guard = Some(guard);
        let (socket, _) = self.guard.as_ref().ok_or(Error::Lost)?;
        channel::send(socket, &self.start)
    }

    pub fn pid(&self) -> Result<i32> {
        Ok(self.guard.as_ref().ok_or(Error::Lost)?.1.id() as i32)
    }
}

impl Runner for Driver<'_> {
    fn dispatch(
        &mut self,
        r: Request<'_>,
        payload: &str,
        checkpoint: &mut dyn FnMut(&Row) -> Result<()>,
    ) -> Result<Row> {
        if self.start.since().is_err() || self.cancel.load(Ordering::Acquire) {
            return Err(Error::Unsent);
        }

        ensure(
            self.next < self.start.phases()
                && (self.next == 0) == r.input_sha256.is_none()
                && r.input_sha256.is_some() == r.artifact.is_some()
                && digest(payload.as_bytes()) == r.input_sha256.unwrap_or(r.source_sha256),
        )?;
        self.next += 1;

        if self.next == 1 {
            self.connect()?;
        }

        let (socket, _) = self.guard.as_ref().ok_or(Error::Lost)?;
        channel::send(
            socket,
            &Some(Phase {
                attempt: r.attempt.into(),
                source: r.source_sha256.into(),
                input: r.input_sha256.map(String::from),
                artifact: r.artifact.map(String::from),
                payload: payload.into(),
            }),
        )?;
        loop {
            match channel::receive(socket)? {
                Reply::Progress(row) => {
                    // Let the owner persist a bounded rejection before closing
                    // the channel. The observer also requires an exact match.
                    checkpoint(&row)?;
                    ensure(
                        row.attempt == r.attempt && row.input_sha256.as_deref() == r.input_sha256,
                    )?;
                    channel::send(socket, &true)?;
                }
                Reply::Result(row) => return Ok(row),
                Reply::Disposed(_) => return Err(Error::Held),
            }
        }
    }

    fn finish(&mut self) -> Result<Closed> {
        let guard = self.pid()?;
        let (socket, child) = self.guard.as_mut().ok_or(Error::Lost)?;
        channel::send(socket, &None::<Phase>)?;
        let Reply::Disposed(claim) = channel::receive(socket)? else {
            return Err(Error::Held);
        };
        ensure(claim == self.start.claim)?;
        let exit = channel::wait(child)?;
        self.guard.take();
        Ok(Closed {
            claim,
            guard,
            exit,
            disposed: true,
        })
    }
}

impl Drop for Driver<'_> {
    fn drop(&mut self) {
        if let Some((socket, mut child)) = self.guard.take() {
            let _ = socket.shutdown(Shutdown::Both);
            let _ = child.wait();
        }
    }
}
