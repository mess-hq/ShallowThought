//! Private, user-local execution. A connection carries one request. Only a
//! new submission or explicit trusted control can authorize execution.

mod client;
mod lock;
mod observer;
mod owner;
mod registry;
mod server;
mod transport;
mod view;

use std::fs::DirBuilder;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Error, Source, planning, process, recovery::Inspection, store};
use view::{Listing, Snapshot};

pub(crate) use client::admin;
pub(super) use client::qualification_ready;
pub(super) use lock::{HomeLock, owner_absent};
pub(super) use observer::foreground;
pub(crate) use observer::{attach, detach, write_observation};
#[cfg(test)]
pub(super) use owner::cancellation_hints;
#[cfg(test)]
pub(super) use server::before_recovery;
pub(crate) use server::serve;
const SOCKET: &str = "daemon.sock";
const MAX_REQUEST: usize = 64 * 1024;
// Planning carries the escaped preview in memory over the private socket.
// Keep the existing bound for every other request.
pub(super) const MAX_FRAME: usize = 256 * 1024;
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
pub(crate) const DEFAULT_LIST_LIMIT: u16 = 25;
pub(crate) const MAX_LIST_LIMIT: u16 = 100;
const TIMEOUT: Duration = Duration::from_secs(10);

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
// of a Request, Reply or Snapshot changes. Version 24 carries the optional
// cross-process disclosure digest in private planning submissions.
fn protocol() -> u32 {
    #[cfg(test)]
    if std::env::var_os("THO_TEST_OLD_PROTOCOL").is_some() {
        return 23;
    }

    24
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
        environment: PathBuf,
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
    QualificationStatus,
    Planning(planning::Task),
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
            Self::Planning(_) | Self::CancelPlanning(_) | Self::SettlePlanning(_) => {
                Err(Error::PlanningReceiptUnconfirmed(
                    "request receipt unconfirmed. Reopen the draft and check its history before any new request",
                ))
            }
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

pub(super) fn managed_status(inspection: Inspection, json: bool) -> Result<String, Error> {
    let view = Snapshot::by_path(inspection)?;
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
    QualificationBoundary(Option<String>),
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

/// For display only. A free lock or verified successor rules out the
/// original worker. An unreadable marker does not prove it has left.
pub(super) fn owner_departed(dir: &Path, instance: &str) -> bool {
    matches!(owner_absent(dir), Ok(true)) || owner_replaced(dir, instance)
}

/// A successor can hold the lock before it records the prior owner's
/// losses. Readers that check the lock separately keep their error policy.
pub(super) fn owner_replaced(dir: &Path, instance: &str) -> bool {
    transport::Identity::read(dir).is_ok_and(|id| id.instance != instance)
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

fn private_home() -> Result<PathBuf, Error> {
    home(HomeAccess::Manage)?.ok_or_else(|| invalid("cannot create private experiment history"))
}

pub(super) fn plan(
    job: planning::Task,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), Error> {
    let id = job.id().to_owned();

    match client::planning(&Request::Planning(job), cancel)? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(Error::PlanningReceiptUnconfirmed(
            "request receipt unconfirmed. Reopen the draft before taking action",
        )),
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Preserve the separate owner controls for planning clients"
    )
)]
pub(super) fn cancel_planning(id: &str) -> Result<(), Error> {
    match client::managed(&Request::CancelPlanning(id.into()))? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(invalid("cancellation unconfirmed. Reopen the draft")),
    }
}

pub(crate) fn settle_planning(id: &str) -> Result<(), Error> {
    match client::managed(&Request::SettlePlanning(id.into()))? {
        Reply::Planning(saved) if saved == id => Ok(()),
        _ => Err(Error::PlanningReceiptUnconfirmed(
            "accounting receipt unconfirmed. Check the saved request before taking action",
        )),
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
