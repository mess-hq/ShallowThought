//! Private, user-local execution. A connection carries one request. Only a
//! new submission or explicit trusted control can authorize execution.

mod client;
mod owner;
mod registry;
mod server;
mod terminal;
mod transport;
mod view;

use std::fs::{DirBuilder, File, TryLockError};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Error, Source, planning, process, store};
use view::{Listing, Snapshot};

pub(crate) use client::admin;
pub(super) use client::owner_absent;
pub(crate) use server::serve;
pub(crate) use terminal::{attach, run};
pub(super) use terminal::{check, emit, foreground, input, observe, recent};

const SOCKET: &str = "daemon.sock";
const MAX_REQUEST: usize = 64 * 1024;
// Planning carries the escaped preview in memory over the private socket.
// Keep the existing bound for every other request.
const MAX_FRAME: usize = 256 * 1024;
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
pub(crate) const DEFAULT_LIST_LIMIT: u16 = 25;
// Few enough to leave room for drafts and the prompt on a small terminal.
const MENU_LIST_LIMIT: u16 = 5;
pub(crate) const MAX_LIST_LIMIT: u16 = 100;
const TIMEOUT: Duration = Duration::from_secs(10);
// A menu can open without its list, so it does not wait as long for an owner.
const MENU_TIMEOUT: Duration = Duration::from_secs(3);

/// Only managed work creates the home. A read-only history can still be
/// inspected, but cannot supply defaults for new work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HomeAccess {
    Inspect,
    Settings,
    Manage,
}

// Inspection skips the executable check, so this number alone tells a client
// whether it can decode the owner's replies. Bump it whenever the wire shape
// of a Request, Reply or Snapshot changes. Version 8 adds planning grants
// and cancellation without changing any run or bundle formats.
fn protocol() -> u32 {
    #[cfg(test)]
    if std::env::var_os("THO_TEST_OLD_PROTOCOL").is_some() {
        return 0;
    }

    8
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Control {
    Pause,
    Resume {
        trust_local: bool,
        candidate_sha256: Option<String>,
    },
    Generate(Box<super::worker::Launch>),
    Research {
        trust_local: bool,
        launch: Box<super::worker::Launch>,
    },
    Retry {
        trust_local: bool,
        attempt_id: String,
    },
    Cancel,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Request {
    Hello,
    Start,
    Stop,
    Retire,
    Planning(Box<planning::Submission>),
    CancelPlanning(String),
    SettlePlanning(String),
    Submit {
        submission: Source,
        out: PathBuf,
        inputs: String,
        path: Vec<u8>,
    },
    List {
        limit: u16,
        before: Option<String>,
        watch: bool,
    },
    Attach(String),
    Status(String),
    Candidate(String),
    Control {
        id: String,
        action: Control,
        path: Vec<u8>,
    },
}

impl Request {
    fn limit(&self) -> usize {
        if matches!(self, Self::Planning(_)) {
            MAX_FRAME
        } else {
            MAX_REQUEST
        }
    }

    /// A receipt can be lost after the owner has committed the action.
    /// Only a run submission can retry once against its recorded identity.
    /// For idempotent reads there is no submission to reconcile.
    fn lost_receipt(&self, repeated: bool) -> Result<bool, Error> {
        match self {
            Self::Planning(_) | Self::CancelPlanning(_) | Self::SettlePlanning(_) => Err(invalid(
                "planning receipt unconfirmed. Reopen the draft and check its history before any new request",
            )),
            Self::Control { id, .. } => Err(invalid(format!(
                "action unconfirmed. Check tho status {id} before taking another action"
            ))),
            Self::Stop => Err(invalid("stop unconfirmed. Check tho daemon status")),
            Self::Submit { .. } if repeated => Err(invalid("reply lost again")),
            Self::Submit { .. } => Ok(true),
            _ => Ok(false),
        }
    }

    pub(crate) fn control(id: String, action: Control) -> Self {
        let path = if matches!(
            action,
            Control::Resume { .. }
                | Control::Retry { .. }
                | Control::Generate(_)
                | Control::Research { .. }
        ) {
            process::search_path().into_vec()
        } else {
            Vec::new()
        };
        Self::Control { id, action, path }
    }

    fn submission(submission: Source, out: PathBuf) -> Result<Self, Error> {
        let (material, plan) = submission.resolve(&process::search_path())?;
        Self::resolved(submission, &out, material.identity(plan.as_ref())?)
    }

    fn resolved(submission: Source, out: &Path, inputs: String) -> Result<Self, Error> {
        let (out, _) = store::paths(out)?;
        Ok(Self::Submit {
            submission,
            out,
            inputs,
            path: process::search_path().into_vec(),
        })
    }
}

pub(super) fn managed_status(store: &store::Store, json: bool) -> Result<String, Error> {
    let view = Snapshot::by_path(store)?;
    view::render(Reply::Status(Box::new(view)), json, false)
}

// Keep negotiation and conditional retirement stable across protocol changes.
// A request sent to a successor after an idle exit cannot act on that owner.
#[derive(Serialize, Deserialize)]
struct Message<T = Request> {
    instance: String,
    request: T,
}

#[derive(Clone, Serialize, Deserialize)]
struct Ready {
    instance: String,
    protocol: u32,
    executable: String,
    pid: u32,
}

#[derive(Serialize, Deserialize)]
enum Reply {
    Ready(Ready),
    Stopped,
    Changed,
    Planning(String),
    Accepted {
        run_id: String,
        deadline_unix_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_id: Option<String>,
    },
    List {
        entries: Vec<Listing>,
        next: Option<String>,
    },
    Status(Box<Snapshot>),
    Candidate(String),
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

const REMEDY: &str = "Restore the original private home for managed runs";

/// Where the private home belongs. Nothing has been checked or created.
pub(super) fn home_path() -> Result<PathBuf, Error> {
    if let Some(dir) = std::env::var_os("THO_HOME") {
        return Ok(dir.into());
    }

    let home = std::env::var_os("HOME")
        .ok_or_else(|| invalid(format!("set HOME or THO_HOME. {REMEDY}")))?;
    Ok(PathBuf::from(home).join(".tho"))
}

pub(super) fn home(access: HomeAccess) -> Result<Option<PathBuf>, Error> {
    home_at(&home_path()?, access)
}

pub(super) fn home_at(dir: &Path, access: HomeAccess) -> Result<Option<PathBuf>, Error> {
    // A trailing slash or /. makes even lstat follow the final link. Strip
    // them without resolving parent links or changing the meaning of "..".
    let dir: PathBuf = dir.components().collect();
    let unusable = |reason: &dyn std::fmt::Display| invalid(format!("{dir:?}: {reason}. {REMEDY}"));

    if !dir.is_absolute() {
        return Err(unusable(&"use an absolute path for the private home"));
    }

    if access == HomeAccess::Manage
        && let Err(e) = DirBuilder::new().mode(0o700).create(&dir)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(unusable(&e));
    }

    let meta = match dir.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if access != HomeAccess::Manage && e.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        Err(e) => return Err(unusable(&e)),
    };

    let mode = meta.mode() & 0o777;
    let allowed = mode == 0o700 || (access == HomeAccess::Inspect && mode == 0o500);

    if !meta.is_dir() || !allowed || meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(unusable(
            &"use a directory you own (mode 0700) as the private home, never a symlink",
        ));
    }

    dir.canonicalize().map(Some).map_err(|e| unusable(&e))
}

/// Proof that this process is the only execution owner of a private home.
/// A write that assumes no other owner takes it instead of a bare path.
pub(super) struct HomeLock {
    dir: PathBuf,
    _file: File,
}

impl HomeLock {
    fn acquire(dir: &Path) -> Result<Option<Self>, Error> {
        let file = File::open(dir)?;

        match file.try_lock() {
            Ok(()) => Ok(Some(Self {
                dir: dir.into(),
                _file: file,
            })),
            // Another candidate won or an offline reader still holds a snapshot.
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    #[cfg(test)]
    pub(super) fn held(dir: &Path) -> Self {
        Self::acquire(dir).unwrap().unwrap()
    }
}

fn private_home() -> Result<PathBuf, Error> {
    home(HomeAccess::Manage)?.ok_or_else(|| invalid("cannot create private experiment history"))
}

pub(super) fn plan(
    job: planning::Submission,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), Error> {
    let id = job.id().to_owned();

    match client::planning(&Request::Planning(Box::new(job)), cancel)? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(invalid(
            "planning receipt unconfirmed. Reopen the draft before taking action",
        )),
    }
}

pub(super) fn cancel_planning(id: &str) -> Result<(), Error> {
    match client::managed(&Request::CancelPlanning(id.into()))? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(invalid("cancellation unconfirmed. Reopen the draft")),
    }
}

pub(super) fn settle_planning(id: &str) -> Result<(), Error> {
    match client::managed(&Request::SettlePlanning(id.into()))? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(invalid("record unconfirmed. Reopen the draft")),
    }
}

pub(crate) fn candidate(id: String) -> Result<String, Error> {
    match client::inspect(&Request::Candidate(id))? {
        Reply::Candidate(source) => Ok(source),
        _ => Err(invalid("unexpected candidate reply")),
    }
}

pub(crate) fn request(request: Request, json: bool) -> Result<String, Error> {
    let reply = match &request {
        Request::Status(id) => {
            client::inspect(&request).map_err(|e| invalid(format!("{id}: {e}")))?
        }
        Request::List { .. } => client::inspect(&request)?,
        Request::Control { id, .. } => {
            client::managed(&request).map_err(|e| invalid(format!("{id}: {e}")))?
        }
        _ => return Err(invalid("invalid experiment request")),
    };
    view::render(
        reply,
        json,
        matches!(
            request,
            Request::List {
                before: Some(_),
                ..
            }
        ),
    )
}

fn executable() -> Result<String, Error> {
    Ok(super::bundle::digest(&process::file_digest(
        std::env::current_exe()?,
    )?))
}
