//! A private, local request socket. A client gets one fresh reply per
//! connection. An observer owns neither the run nor an execution lease.

mod owner;
mod registry;
mod server;
mod view;

use std::fs::DirBuilder;
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::Error;
use view::{Listing, Snapshot};

pub(crate) use server::serve;

const SOCKET: &str = "daemon.sock";
const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
pub(crate) const DEFAULT_LIST_LIMIT: u16 = 25;
pub(crate) const MAX_LIST_LIMIT: u16 = 100;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Control {
    Pause,
    Resume { trust_local: bool },
    Cancel,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Request {
    Ping,
    Stop,
    Submit { submission: PathBuf, out: PathBuf },
    List { limit: u16, before: Option<String> },
    Status(String),
    Control { id: String, action: Control },
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Ready(u32),
    Stopped,
    Accepted {
        run_id: String,
        deadline_unix_ms: u64,
    },
    List {
        entries: Vec<Listing>,
        next: Option<String>,
    },
    Status(Box<Snapshot>),
    Error(String),
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

pub(crate) fn run_id(argument: &Path) -> Option<String> {
    let text = argument.to_str()?;
    let id = text.strip_prefix("run-")?;
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
}

fn home(create: bool) -> Result<PathBuf, Error> {
    let dir = match std::env::var_os("THO_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => {
            PathBuf::from(std::env::var_os("HOME").ok_or_else(|| invalid("set HOME or THO_HOME"))?)
                .join(".tho")
        }
    };
    if !dir.is_absolute() {
        return Err(invalid("use an absolute service directory"));
    }
    if create
        && let Err(e) = DirBuilder::new().mode(0o700).create(&dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    let meta = dir.symlink_metadata().map_err(|e| {
        invalid(format!(
            "service directory unavailable ({e}). Use tho daemon start"
        ))
    })?;
    if !meta.is_dir()
        || meta.mode() & 0o077 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(invalid(
            "service directory must be a private directory owned by this user (mode 0700)",
        ));
    }
    Ok(dir.canonicalize()?)
}

fn call_at(dir: &Path, request: &Request) -> Result<Reply, Error> {
    let mut stream = UnixStream::connect(dir.join(SOCKET))
        .map_err(|e| invalid(format!("daemon unavailable ({e}). Use tho daemon start")))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut frame = serde_json::to_vec(request)?;
    frame.push(b'\n');
    if frame.len() > MAX_REQUEST {
        return Err(invalid("request too large"));
    }
    stream.write_all(&frame)?;
    frame.clear();
    BufReader::new(stream)
        .take(MAX_RESPONSE as u64)
        .read_until(b'\n', &mut frame)?;
    if !frame.ends_with(b"\n") {
        return Err(invalid(
            "daemon reply lost. Inspect tho list before retrying",
        ));
    }
    match serde_json::from_slice(&frame)? {
        Reply::Error(message) => Err(invalid(message)),
        reply => Ok(reply),
    }
}

pub(crate) fn start() -> Result<String, Error> {
    let dir = home(true)?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(["daemon", "serve"])
        .current_dir("/")
        .env("THO_HOME", &dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let until = Instant::now() + TIMEOUT;
    loop {
        if child.try_wait()?.is_some() {
            let mut diagnostic = String::new();
            if let Some(stderr) = child.stderr.take() {
                stderr.take(4096).read_to_string(&mut diagnostic)?;
            }
            return Err(invalid(format!(
                "daemon failed to start: {}",
                diagnostic.trim()
            )));
        }
        if let Ok(Reply::Ready(pid)) = call_at(&dir, &Request::Ping)
            && pid == child.id()
        {
            return Ok(format!("daemon ready (pid {pid})"));
        }
        if Instant::now() >= until {
            return Err(invalid("daemon readiness unconfirmed. Inspect tho list"));
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) fn request(mut request: Request, json: bool) -> Result<String, Error> {
    if let Request::Submit { submission, out } = &mut request {
        *submission = std::path::absolute(&*submission)?;
        *out = std::path::absolute(&*out)?;
    }
    match call_at(&home(false)?, &request)? {
        Reply::Stopped => Ok("daemon stopped".into()),
        Reply::Accepted {
            run_id,
            deadline_unix_ms,
        } if json => Ok(serde_json::json!({
            "accepted":true,"run_id":run_id,"deadline_unix_ms":deadline_unix_ms
        })
        .to_string()),
        Reply::Accepted { run_id, .. } => Ok(run_id),
        Reply::Status(snapshot) if json => Ok(serde_json::to_string(&snapshot)?),
        Reply::Status(snapshot) => Ok(snapshot.render()),
        Reply::List { entries, .. } if json => Ok(serde_json::to_string(&entries)?),
        Reply::List { entries, .. } if entries.is_empty() => Ok(match request {
            Request::List {
                before: Some(_), ..
            } => "No older managed runs".into(),
            _ => "daemon ready. No managed runs".into(),
        }),
        Reply::List { entries, next } => {
            let count = entries.len();
            let mut text = entries
                .into_iter()
                .map(|entry| match entry {
                    Listing::Run(view) => view.render(),
                    Listing::Unavailable {
                        run_id,
                        destination,
                        diagnostic,
                    } => format!("{run_id} at {destination:?} unavailable: {diagnostic:?}"),
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            if let Some(id) = next {
                text.push_str(&format!(
                    "\n\nFor older runs, use tho list --limit {count} --before {id}"
                ));
            }
            Ok(text)
        }
        _ => Err(invalid("unexpected daemon reply")),
    }
}

// Stay in canonical mode so even SIGKILL cannot strand a terminal in raw mode.
fn quit(input: &io::Stdin) -> io::Result<bool> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    if !input.is_terminal() {
        return Ok(false);
    }
    let mut fds = [PollFd::new(input, PollFlags::IN)];
    if poll(&mut fds, Some(&Timespec::default()))? == 0 {
        return Ok(false);
    }
    let mut buf = [0; 128];
    let n = rustix::io::read(input, &mut buf[..])?;
    Ok(n == 0 || buf[..n].starts_with(b"q"))
}

pub(crate) fn attach(id: String, out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
    let input = io::stdin();
    let request = Request::Status(id);
    let dir = home(false)?;
    while !cancel.load(Ordering::Relaxed) {
        let reply = call_at(&dir, &request)
            .map_err(|e| invalid(format!("disconnected, view is stale: {e}")))?;
        let Reply::Status(snapshot) = reply else {
            return Err(invalid("unexpected daemon reply"));
        };
        let frame = format!(
            "{}\nDetach with q then Enter or Ctrl-C. Cancellation requires tho cancel.\n",
            snapshot.render()
        );
        if let Err(e) = out.write_all(frame.as_bytes()).and_then(|()| out.flush()) {
            if e.kind() == io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(e.into());
        }
        if !snapshot.watching() {
            return Ok(());
        }
        for _ in 0..10 {
            if cancel.load(Ordering::Relaxed) || quit(&input)? {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}
