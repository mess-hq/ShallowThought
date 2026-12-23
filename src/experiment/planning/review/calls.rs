//! A grant names one operation. Only a request digest crosses the socket
//! alongside the new message. The owner rebuilds the context locally.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{
    super::{
        Grant, Launches, Settings, digest, hash, hex, inventory::MAX_SELECTED, settings::Binding,
    },
    Brief, Continuation, Error, Excerpt, Review, Role, Stamp,
    contract::{self, Request},
    invalid,
    journal::{self, Entry},
    planning, stale,
    turns::{Completion, Mark},
};
use crate::experiment::{
    definition::agents::DraftSettings,
    process, store,
    worker::{ReadOnlyReply, reviewable},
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
    pub(super) fn new(
        db: &Connection,
        request: &Request,
        message: &str,
        settings: Settings,
    ) -> Result<Self, Error> {
        Ok(Self {
            id: format!("review-{}", store::random_id(db)?),
            role: request.role,
            message: message.into(),
            stdin_sha256: hash(request)?,
            schema_sha256: digest(request.role.schema().as_bytes()),
            settings,
        })
    }

    pub fn model(&self) -> &str {
        self.settings.runtime.live().map_or("unknown", |r| r.model)
    }

    pub(super) fn grant(&self, stamp: &Stamp) -> Result<Grant, Error> {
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
    launch: Launches,
    path: Vec<u8>,
}

impl Preview {
    pub fn prepare(review: &Review, home: &Path, role: Role, message: &str) -> Result<Self, Error> {
        review.check_turn(role)?;
        let launch = Launches::prepare(home, review.draft(), role.need())?;
        Self::freeze(review, home, role, message, launch, process::search_path())
    }

    pub(in crate::experiment::planning) fn freeze(
        review: &Review,
        home: &Path,
        role: Role,
        message: &str,
        launch: Launches,
        path: OsString,
    ) -> Result<Self, Error> {
        review.check_turn(role)?;
        let settings = Settings::bind(
            &DraftSettings::preview(
                home,
                &planning::open(home)?,
                review.draft(),
                role.need(),
                &path,
            )?,
            role.need(),
            &launch,
            &path,
        )?;
        let request = bounded(review, role, message)?;
        let inputs = Inputs::new(&planning::open(home)?, &request, message, settings)?;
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
    pub(in crate::experiment::planning) launch: Launches,
    pub(in crate::experiment::planning) path: Vec<u8>,
}

impl Submission {
    pub(in crate::experiment::planning) fn id(&self) -> &str {
        &self.inputs.id
    }

    pub(in crate::experiment::planning) fn binding(&self, home: &Path) -> Binding {
        Binding {
            home: home.into(),
            draft: self.stamp.source.draft.clone(),
            need: self.inputs.role.need(),
            approved: self.inputs.settings.clone(),
        }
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
        let preview = DraftSettings::confirmed(
            home,
            db,
            review.draft(),
            inputs.role.need(),
            &inputs.settings.profile,
        )?;
        let settings = Settings::bind(
            &preview,
            inputs.role.need(),
            &self.launch,
            OsStr::from_bytes(&self.path),
        )?;

        if settings != inputs.settings
            || inputs.schema_sha256 != digest(inputs.role.schema().as_bytes())
            || inputs.stdin_sha256 != hash(&request)?
            || self.grant != inputs.grant(&self.stamp)?
        {
            return Err(invalid(
                "review settings or preview changed. Reload and try again",
            ));
        }

        preview.pin(db)?;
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer_stdin: Option<String>,
}

impl Intent {
    pub(super) fn consistent(&self, review: &Review, legacy: bool) -> Result<bool, Error> {
        let i = &self.inputs;
        let s = &i.settings;
        let request = Request::build(review, i.role, &i.message, legacy);

        let message = if i.role == Role::Methodology {
            !legacy
                && i.message.is_empty()
                && self.reviewer_stdin.as_deref() == Some(&serde_json::to_string(&request)?)
        } else {
            self.reviewer_stdin.is_none() && !i.message.trim().is_empty() && reviewable(&i.message)
        };

        Ok(i.id.strip_prefix("review-").is_some_and(|id| hex(id, 32))
            && !self.owner.is_empty()
            && !self.build.is_empty()
            && self.authorized(review, legacy)?
            && s.consistent(i.role.need(), legacy)
            && message
            && i.stdin_sha256 == hash(&request)?
            && i.schema_sha256 == digest(i.role.schema().as_bytes()))
    }

    fn authorized(&self, review: &Review, legacy: bool) -> Result<bool, Error> {
        if let Some(parent) = &self.parent {
            return Ok(!legacy
                && review
                    .permit
                    .as_ref()
                    .is_some_and(|p| p.allows(self, parent)));
        }

        let mut grant = self.inputs.grant(&review.stamp())?;

        if legacy {
            grant.name = match self.inputs.role {
                Role::Change => "codex-review-change-v1".into(),
                Role::Ask => "codex-review-ask-v1".into(),
                Role::Methodology => return Ok(false),
            };
        }

        Ok(self.grant == grant
            && self
                .inputs
                .settings
                .seconds
                .checked_mul(1000)
                .is_some_and(|ms| self.deadline_ms.checked_sub(self.accepted_ms) == Some(ms)))
    }
}

pub(in crate::experiment::planning) struct Job {
    home: PathBuf,
    proposal: String,
    pub id: String,
    pub deadline_ms: u64,
    pub model: String,
    pub conditional: bool,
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
    ) -> Result<(Self, Launches, Vec<u8>), Error> {
        let proposal = job.stamp.source.proposal.clone();
        journal::append(home, &proposal, |review, db| {
            let request = job.check(home, db, review)?;
            let inputs = job.inputs;
            let seconds = inputs.settings.seconds;
            let now = store::now_ms()?;
            let deadline_ms = now + seconds * 1000;
            let intent = Intent {
                inputs,
                grant: job.grant,
                owner: owner.into(),
                build: build.into(),
                accepted_ms: now,
                deadline_ms,
                parent: None,
                reviewer_stdin: reviewer_stdin(&request)?,
            };
            let next = Self::new(home, review, &intent, request);
            Ok((
                Entry::Intent(Box::new(intent)),
                (next, job.launch, job.path),
            ))
        })
    }

    pub(super) fn new(home: &Path, review: &Review, intent: &Intent, request: Request) -> Self {
        Self {
            home: home.into(),
            proposal: review.id().into(),
            id: intent.inputs.id.clone(),
            deadline_ms: intent.deadline_ms,
            model: intent.inputs.model().to_owned(),
            conditional: intent.parent.is_some(),
            request: Some(request),
        }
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
        operation_expired: bool,
    ) -> Result<Option<Continuation>, Error> {
        journal::append(&self.home, &self.proposal, |review, _| {
            let done = Completion::new(
                review,
                &self.id,
                reply,
                elapsed_ms,
                settled_ms,
                operation_expired,
            )?;
            let next = done
                .revision_sha256
                .as_ref()
                .map(|sha| Continuation::new(&self.home, &self.proposal, &self.id, sha));
            Ok((Entry::Completion(Box::new(done)), next))
        })
    }
}

pub(super) fn reviewer_stdin(request: &Request) -> Result<Option<String>, Error> {
    if request.role == Role::Methodology {
        return Ok(Some(serde_json::to_string(request)?));
    }

    Ok(None)
}

pub(super) fn bounded(review: &Review, role: Role, message: &str) -> Result<Request, Error> {
    if role == Role::Methodology && !message.is_empty() {
        return Err(invalid("methodology review takes no message"));
    }

    if role != Role::Methodology && !contract::prose(message) {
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
