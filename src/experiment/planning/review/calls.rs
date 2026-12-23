//! A grant names one exact turn. Only a request digest crosses the socket
//! alongside the new message. The owner rebuilds the context locally.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    super::{CONFIGURE, Grant, Settings, digest, hash, hex, inventory::MAX_SELECTED, sha256},
    Brief, Error, Excerpt, Review, Role, Stamp,
    contract::{self, Request},
    invalid,
    journal::{self, Entry},
    planning, stale,
    turns::{Completion, Mark},
};
use crate::experiment::{
    definition, process, store,
    worker::{Launch, ReadOnlyReply, Runtime, reviewable},
};

// A disclosure limit at admission, never a reason to truncate a constraint
// or refuse an old record written under a different limit.
const MAX_INPUT: usize = 192 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inputs {
    pub id: String,
    pub role: Role,
    pub message: String,
    pub stdin_sha256: String,
    pub schema_sha256: String,
    pub settings: Settings,
}

impl Inputs {
    pub fn model(&self) -> &str {
        self.settings.runtime.live().map_or("unknown", |r| r.model)
    }

    fn grant(&self, stamp: &Stamp) -> Result<Grant, Error> {
        Ok(Grant {
            name: self.role.grant().into(),
            inputs_sha256: hash(&(stamp, self))?,
        })
    }
}

pub(in crate::experiment) struct Preview {
    pub(super) stamp: Stamp,
    pub(super) inputs: Inputs,
    pub(super) request: Request,
    launch: Box<Launch>,
    path: Vec<u8>,
}

impl Preview {
    pub fn prepare(review: &Review, home: &Path, role: Role, message: &str) -> Result<Self, Error> {
        review.check_turn(role)?;
        let launch = definition::planning_launch(home).map_err(|_| invalid(CONFIGURE))?;
        Self::freeze(review, home, role, message, launch, process::search_path())
    }

    pub(in crate::experiment::planning) fn freeze(
        review: &Review,
        home: &Path,
        role: Role,
        message: &str,
        launch: Box<Launch>,
        path: OsString,
    ) -> Result<Self, Error> {
        review.check_turn(role)?;
        let settings = Settings::check(home, &launch, &path)?;
        let request = bounded(review, role, message)?;
        let inputs = Inputs {
            id: format!("review-{}", store::random_id(&planning::open(home)?)?),
            role,
            message: message.into(),
            stdin_sha256: hash(&request)?,
            schema_sha256: digest(role.schema().as_bytes()),
            settings,
        };
        Ok(Self {
            stamp: review.stamp(),
            request,
            inputs,
            launch,
            path: path.into_vec(),
        })
    }

    pub fn grant(self) -> Result<Submission, Error> {
        Ok(Submission {
            grant: self.inputs.grant(&self.stamp)?,
            stamp: self.stamp,
            inputs: self.inputs,
            launch: self.launch,
            path: self.path,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    stamp: Stamp,
    inputs: Inputs,
    grant: Grant,
    pub(in crate::experiment::planning) launch: Box<Launch>,
    pub(in crate::experiment::planning) path: Vec<u8>,
}

impl Submission {
    pub(in crate::experiment::planning) fn id(&self) -> &str {
        &self.inputs.id
    }

    fn check(&self, home: &Path, db: &Connection, review: &Review) -> Result<Request, Error> {
        if !review.current() || self.stamp != review.stamp() {
            return Err(stale());
        }

        let inputs = &self.inputs;
        review.check_turn(inputs.role)?;

        if planning::fetch(db, None, None)?.is_some() || journal::active(db)?.is_some() {
            return Err(invalid("another request holds the execution slot"));
        }

        let request = bounded(review, inputs.role, &inputs.message)?;
        let settings = Settings::check(home, &self.launch, OsStr::from_bytes(&self.path))?;

        if settings != inputs.settings || inputs.stdin_sha256 != hash(&request)? {
            return Err(invalid(
                "review settings or preview changed. Reload and try again",
            ));
        }

        Ok(request)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    pub inputs: Inputs,
    pub grant: Grant,
    pub owner: String,
    pub build: String,
    pub accepted_ms: u64,
    pub deadline_ms: u64,
}

impl Intent {
    pub(super) fn consistent(&self, review: &Review) -> Result<bool, Error> {
        let i = &self.inputs;
        let s = &i.settings;
        let grant = i.grant(&review.stamp())?;
        Ok(i.id.strip_prefix("review-").is_some_and(|id| hex(id, 32))
            && !self.owner.is_empty()
            && !self.build.is_empty()
            && self.grant.name == grant.name
            && self.grant.inputs_sha256 == grant.inputs_sha256
            && matches!(s.runtime, Runtime::Codex { .. })
            && sha256(&s.launch_sha256)
            && sha256(&s.environment_sha256)
            && s.seconds > 0
            && s.seconds
                .checked_mul(1000)
                .is_some_and(|ms| self.deadline_ms.checked_sub(self.accepted_ms) == Some(ms))
            && !i.message.trim().is_empty()
            && reviewable(&i.message)
            && i.stdin_sha256 == hash(&Request::new(review, i.role, &i.message))?
            && i.schema_sha256 == digest(i.role.schema().as_bytes()))
    }
}

pub(in crate::experiment::planning) struct Job {
    home: PathBuf,
    proposal: String,
    pub id: String,
    pub draft: String,
    pub deadline_ms: u64,
    pub seconds: u64,
    pub model: String,
    pub request: Option<Request>,
}

impl Job {
    /// Admission and durable launch intent share one commit. If the owner
    /// dies after this, even before spawn, a human must account for the call.
    pub fn admit(
        home: &Path,
        job: Submission,
        owner: &str,
        build: &str,
    ) -> Result<(Self, Box<Launch>, Vec<u8>), Error> {
        let proposal = job.stamp.source.proposal.clone();
        journal::append(home, &proposal, |review, db| {
            let request = job.check(home, db, review)?;
            let inputs = job.inputs;
            let seconds = inputs.settings.seconds;
            let now = store::now_ms()?;
            let deadline_ms = now + seconds * 1000;
            let next = Self {
                home: home.into(),
                proposal: proposal.clone(),
                id: inputs.id.clone(),
                draft: review.draft().into(),
                deadline_ms,
                seconds,
                model: inputs.model().to_owned(),
                request: Some(request),
            };
            let intent = Intent {
                inputs,
                grant: job.grant,
                owner: owner.into(),
                build: build.into(),
                accepted_ms: now,
                deadline_ms,
            };
            Ok((
                Entry::Intent(Box::new(intent)),
                (next, job.launch, job.path),
            ))
        })
    }

    /// The saved review decides, inside the write transaction.
    pub fn cancel(&self) -> Result<(), Error> {
        journal::append(&self.home, &self.proposal, |review, _| {
            review.check_cancel(&self.id)?;
            let entry = Entry::Mark {
                id: self.id.clone(),
                kind: Mark::Cancel,
                at_ms: store::now_ms()?,
            };
            Ok((entry, ()))
        })
    }

    pub fn finish(
        &self,
        reply: ReadOnlyReply,
        elapsed_ms: u64,
        settled_ms: u64,
    ) -> Result<(), Error> {
        journal::append(&self.home, &self.proposal, |review, _| {
            let done = Completion::new(review, &self.id, reply, elapsed_ms, settled_ms)?;
            Ok((Entry::Completion(Box::new(done)), ()))
        })
    }
}

pub(super) fn bounded(review: &Review, role: Role, message: &str) -> Result<Request, Error> {
    if !contract::prose(message) {
        return Err(invalid(
            "use a nonempty review message of at most 4096 bytes without hidden controls",
        ));
    }

    if Brief::frozen(&review.brief).is_err()
        || review.selected.len() > MAX_SELECTED
        || !review.selected.iter().all(Excerpt::admissible)
    {
        return Err(invalid(
            "the frozen material no longer meets disclosure limits. Review locally or request a fresh proposal",
        ));
    }

    let request = Request::new(review, role, message);

    if serde_json::to_vec(&request)?.len() > MAX_INPUT {
        return Err(invalid(
            "review inputs exceed 192 KiB. Nothing was dropped. Edit the draft and request a fresh proposal",
        ));
    }

    Ok(request)
}
