//! Replay only the four fixed installation questions. A report is an
//! observation. An operator must separately attest its exact bytes and
//! the service must still prove it is running that installation.

mod plan;
#[cfg(any(test, target_os = "linux"))]
pub(super) use plan::imports;
pub(super) use plan::{Plan, Readiness, View};

use std::collections::BTreeSet;
use std::io::Read;
use std::num::NonZeroU64;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use super::*;
use crate::experiment::{
    controls::Request,
    execution::{Mode, Record, Status, valid_hash},
};

pub(super) const FIXTURE: &str = "53cfec07c6a1239be193f1c05aa3b0f1b95a077225df820b89c1b25a9a05b03c";
pub(super) const OVERFLOW: &str = "overflow\n";
pub(super) const OWNER: &str = "owner\n";
pub(super) const LIMITED: &str = "cumulative";
pub(super) const NORMAL: &str = "four-checks";

pub(super) fn lowered() -> Policy {
    let mut policy = Policy::proposed();
    policy.build.cpu_ms = NonZeroU64::new(32).unwrap_or(NonZeroU64::MIN);
    policy
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Loss {
    pub active_pid: i32,
    pub active_image: String,
    pub marker_sha256: String,
    pub live_members: Vec<i32>,
    pub owner_exit: Exit,
    pub adopted_guard: Closed,
    pub no_children: bool,
    pub leaves_gone: Vec<String>,
    pub trees_gone: bool,
    pub namespace_gone: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub plan: Plan,
    pub approved: String,
    pub mode: Mode,
    pub preflight: Readiness,
    pub limited: Row,
    pub closed: Closed,
    pub build: Row,
    pub outside: View,
    pub view: Row,
    pub output: Row,
    pub loss: Row,
    pub witness: Loss,
}

impl Report {
    fn verify(&self) -> Result<()> {
        ensure(
            self.mode == Mode::ReviewedFixture
                && self.plan.check()? == self.approved
                && self.preflight.missing().is_none(),
        )?;
        self.proofs()
    }

    pub(super) fn proofs(&self) -> Result<()> {
        let c = &self.plan.candidate;
        cumulative(c, &self.limited, &self.closed)?;
        let artifact = built(c, &self.build)?;
        permitted(c, &artifact, &self.outside, &self.view)?;
        live(c, &artifact, &self.output)?;
        lost(c, &artifact, &self.loss, &self.witness)?;
        let mut leaves = BTreeSet::new();
        let mut earliest = 0;
        let mut starts = 0;

        for item in [
            &self.limited,
            &self.build,
            &self.view,
            &self.output,
            &self.loss,
        ] {
            let tree = item.tree.as_deref().ok_or(Error::Damaged)?;
            let elapsed = item
                .final_reading
                .as_ref()
                .ok_or(Error::Damaged)?
                .usage
                .wall_us;
            ensure(
                tree.starts_with(".tho-")
                    && recipe::package(tree)
                    && !tree.contains('/')
                    && leaves.insert(tree)
                    && item.since_us >= earliest,
            )?;
            earliest = item.since_us.checked_add(elapsed).ok_or(Error::Damaged)?;
            starts += item.steps.len();
        }

        ensure(
            starts == self.plan.starts
                && earliest <= WINDOW_MS * 1000
                && self
                    .witness
                    .leaves_gone
                    .iter()
                    .map(String::as_str)
                    .eq(leaves)
                && self.closed.guard != self.witness.adopted_guard.guard
                && self.outside.owner != self.witness.active_pid
                && self.outside.owner != self.witness.adopted_guard.guard,
        )
    }
}

fn result(c: &Candidate, row: &Row, attempt: &str, trial: Option<(&str, &str)>) -> Result<Record> {
    let selection = Selection {
        candidate: c.clone(),
        report_sha256: digest(b"pending independent observation"),
    };
    let mut pins = selection.pins(Mode::ReviewedFixture)?;
    let mut c = c.clone();

    if attempt == "cumulative-1" {
        c.policy = lowered();
        pins.build = c.policy.build;
        pins.policy = c.sha256()?;
    }

    let input = trial.map(|(_, input)| digest(input.as_bytes()));
    let request = Request {
        attempt,
        source_sha256: FIXTURE,
        input_sha256: input.as_deref(),
        artifact: trial.map(|(sha, _)| sha),
    };
    Record::decode(&row.record(&c, &pins, request)?).map_err(|_| Error::Damaged)
}

pub(super) fn cumulative(c: &Candidate, row: &Row, guard: &Closed) -> Result<()> {
    let record = result(c, row, "cumulative-1", None)?;
    let [compile, link] = row.steps.as_slice() else {
        return Err(Error::Damaged);
    };
    let limit = lowered().build.cpu_ms.get() * 1000;
    let left = link.left.ok_or(Error::Damaged)?;
    let pid = link.spawned.ok_or(Error::Damaged)?;
    let at = row.intervention.as_ref().ok_or(Error::Damaged)?;
    let mut charges = row.charges();
    let charged = charges
        .next()
        .and_then(|(_, charge, _)| charge)
        .ok_or(Error::Damaged)?;
    let contribution = charges
        .next()
        .and_then(|(_, charge, _)| charge)
        .ok_or(Error::Damaged)?;
    ensure(
        compile
            .after
            .as_ref()
            .is_some_and(|r| r.usage.cpu_us == charged)
            && contribution > 0,
    )?;
    let total = row
        .final_reading
        .as_ref()
        .ok_or(Error::Damaged)?
        .usage
        .cpu_us;
    ensure(
        guard.confirmed(LIMITED)
            && record.status == Status::ResourceLimit
            && row.stop == Some(Stop::Cpu)
            && charged > 0
            && charged < limit
            && at.usage.live(pid)
            && left.cpu_us > 0
            && left.cpu_us <= limit - charged
            && at.usage.cpu_us >= limit
            && at.usage.cpu_us - charged < limit
            && total >= at.usage.cpu_us
            && row.kill_sent == Some(true)
            && link.reaped == Some(Exit::Signal(9))
            && !link.truncated
            && link.product.is_none()
            && record.artifact_sha256.is_none(),
    )
}

pub(super) fn built(c: &Candidate, row: &Row) -> Result<String> {
    let record = result(c, row, "four-checks-1", None)?;
    ensure(record.clean() && row.complete())?;
    record.artifact_sha256.ok_or(Error::Damaged)
}

pub(super) fn permitted(c: &Candidate, artifact: &str, outside: &View, row: &Row) -> Result<()> {
    outside.check()?;
    let record = result(c, row, "four-checks-2", Some((artifact, &outside.input())))?;
    ensure(
        record.clean()
            && row.complete()
            && row.steps[0].stdout == b"view-ok\n"
            && row.steps[0].stderr.is_empty()
            && row
                .final_reading
                .as_ref()
                .is_some_and(|r| r.storage() == (8, 4096)),
    )
}

pub(super) fn live(c: &Candidate, artifact: &str, row: &Row) -> Result<()> {
    let record = result(c, row, "four-checks-3", Some((artifact, OVERFLOW)))?;
    let step = &row.steps[0];
    let pid = step.spawned.ok_or(Error::Damaged)?;
    let request = row.output_request.as_ref().ok_or(Error::Damaged)?;
    ensure(
        request.sent
            && request.at.usage.live(pid)
            && row.stop == Some(Stop::Output)
            && record.status == Status::OutputLimit
            && !record.clean()
            && row.intervention.is_none()
            && step.reaped == Some(Exit::Signal(9))
            && step.capture == Some(Capture::BeforeReap)
            && step.stdout == vec![b'x'; 4096]
            && step.stdout_discarded == 1
            && step.truncated
            && step.stderr == b"writer-ready\n"
            && step.stderr_discarded == 0,
    )
}

fn lost(c: &Candidate, artifact: &str, row: &Row, w: &Loss) -> Result<()> {
    let budget = c.policy.budget(false, row.since_us);
    let [step] = row.steps.as_slice() else {
        return Err(Error::Damaged);
    };
    row.verify_steps(c, &budget, Some(artifact))?;
    let killed = row.intervention.as_ref().ok_or(Error::Damaged)?;
    let after = step.after.as_ref().ok_or(Error::Damaged)?;
    let final_reading = row.final_reading.as_ref().ok_or(Error::Damaged)?;
    ensure(
        row.attempt == "four-checks-4"
            && row.input_sha256 == Some(digest(OWNER.as_bytes()))
            && row.applied == Some(c.policy.applied(&budget.limits))
            && row.stop == Some(Stop::Owner)
            && row.receipt.is_none()
            && row.output_request.is_none()
            && row.kill_sent == Some(true)
            && killed.usage.live(w.active_pid)
            && after.follows(killed)
            && final_reading.follows(after)
            && killed.follows(step.released.as_ref().ok_or(Error::Damaged)?)
            && budget
                .check(Some(after), Some(final_reading), false, false)
                .is_ok()
            && row.disposed()
            && row.unexpected_children.is_empty()
            && step.product.is_none()
            && step.spawned == Some(w.active_pid)
            && step.reaped == Some(Exit::Signal(9))
            && step.stdout == b"active\n"
            && step.stderr.is_empty()
            && !step.truncated
            && step.capture == Some(Capture::Complete)
            && w.marker_sha256 == digest(b"active\n")
            && w.active_image == artifact
            && w.live_members == [w.active_pid]
            && w.owner_exit == Exit::Signal(9)
            && w.adopted_guard.confirmed(NORMAL)
            && w.no_children
            && w.trees_gone
            && w.namespace_gone,
    )
}

fn pinned<T: serde::de::DeserializeOwned + Serialize>(path: &Path, pin: &str) -> Result<T> {
    let mut bytes = Vec::new();
    ensure(valid_hash(pin) && std::fs::symlink_metadata(path)?.is_file())?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure(file.metadata()?.is_file())?;
    file.take(2_097_153).read_to_end(&mut bytes)?;
    ensure(bytes.len() <= 2_097_152 && digest(&bytes) == pin)?;
    let record: T = serde_json::from_slice(&bytes)?;
    ensure(serde_json::to_vec(&record)? == bytes)?;
    Ok(record)
}

pub(super) fn selected(path: &Path, pin: &str) -> Result<Plan> {
    let plan: Plan = pinned(path, pin)?;
    ensure(plan.check()? == pin)?;
    Ok(plan)
}

pub(super) fn inspect(path: &Path, pin: &str) -> Result<String> {
    selected(path, pin)?.description()
}

pub(super) fn verified(path: &Path, pin: &str) -> Result<Report> {
    let report: Report = pinned(path, pin)?;
    report.verify()?;
    Ok(report)
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn replay(path: &Path, pin: &str) -> Result<Selection> {
    let report = verified(path, pin)?;
    Ok(Selection {
        candidate: report.plan.candidate,
        report_sha256: pin.into(),
    })
}

#[cfg(test)]
mod tests;
