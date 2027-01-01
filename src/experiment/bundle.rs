//! A flat bundle with fixed file roles. Recorded strings are never treated as
//! executable commands or as paths to follow during replay.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::evaluate::{Contract, Step, Verdict};
use super::plan::{self, Plan};
use super::process::{Capture, LIMIT, Status};
use super::{Error, investigation, unique, worker};

pub(super) const FILE_LIMIT: usize = 1024 * 1024;
const LIMITATIONS: &str = "Trusted local code. No sandbox or memory limit supplied by tho. Correctness covers only the specified cases. Timings do not establish a speedup.";
const PROBE_LIMITATIONS: &str =
    "Trusted local code without a sandbox, network isolation or memory limit.";
const CHALLENGE_LIMITATIONS: &str = "At most three sequential Codex attempts and four distinct probes, including the incident. One deadline includes downtime. The CLI version is declared. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit.";
const SYNTHESIS_LIMITATIONS: &str = "At most three research attempts, four probes including the incident and one optional read-only synthesis attempt. One deadline includes downtime. The CLI version is declared. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit. Citation checks do not verify the worker's interpretation or establish a root cause.";

const RESEARCH_LIMITATIONS: &str = "At most one Codex research turn. The operator declares the CLI version and requests a model. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit.";
const WORKER_LIMITATIONS: &str = "Scripted fixture only. No model capability is measured. Provider usage is unknown. Trusted local code with separate workspaces, no sandbox, network isolation or memory limit. Correctness covers only the specified cases. One timing pair does not establish a speedup.";
const CODEX_LIMITATIONS: &str = "One Codex CLI generation attempt. The operator reports the CLI version. Read-only requests and separate workspaces do not guarantee blind evaluation. Internal transport retries and cost are unknown. The Go evaluator runs with local privileges without a sandbox, network isolation or memory limit. Correctness covers only the specified cases. A timing pair cannot establish a speedup.";

const LIVE_LIMITATIONS: &str = "One CLI generation attempt. The operator declares the CLI version and requests a model. Runtime controls do not guarantee blind evaluation or a spending cap. The Go evaluator runs with local privileges without a sandbox, network isolation or memory limit. Correctness covers only the specified cases. A timing pair cannot establish a speedup.";

fn investigation_limits(format: investigation::research::Format) -> &'static str {
    match format.version {
        investigation::research::ADAPTIVE => {
            "One slot, four distinct probes including the incident, two worker attempts and two director attempts at most. One deadline includes downtime and any login checks. The CLI version is declared. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit. Citations verify observations only. Director reasons and worker claims cannot establish a cause."
        }
        investigation::research::PORTABLE if format.brief() => SYNTHESIS_LIMITATIONS,
        investigation::research::PORTABLE if format.challenges() => {
            "At most three research attempts and four distinct probes, including the incident. Login checks share the original deadline. The CLI version is declared. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit."
        }
        investigation::research::PORTABLE => {
            "At most one research attempt. The login check shares its deadline. The CLI version is declared. Internal retries and billed cost are unknown. Separate workspaces do not guarantee isolation. Trusted local code runs without a sandbox, network isolation or memory limit."
        }
        9 => SYNTHESIS_LIMITATIONS,
        8 => CHALLENGE_LIMITATIONS,
        7 => RESEARCH_LIMITATIONS,
        _ => PROBE_LIMITATIONS,
    }
}

fn worker_limitations(version: u32) -> &'static str {
    match version {
        3 => WORKER_LIMITATIONS,
        4 => CODEX_LIMITATIONS,
        _ => LIVE_LIMITATIONS,
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Submission {
    pub candidate: String,
    pub claim: String,
}

#[derive(Debug)]
pub(super) struct Inputs {
    submission: Vec<u8>,
    pub checks: Checks,
    pub candidate: Vec<u8>,
}

#[derive(Debug)]
pub(super) struct Experiment {
    pub inputs: Inputs,
    pub claim: String,
}

// An evaluator can be validated even when no campaign selects it. Only the
// trusted contract names its implementations. The launcher is always fixed.
#[derive(Debug)]
pub(super) struct Checks {
    pub spec: Contract,
    pub contract: Vec<u8>,
    pub launcher: Vec<u8>,
    pub evaluator: Vec<u8>,
    pub baseline: Vec<u8>,
}

// Only Ready can enter the assessor. An unanswered assignment has neither a
// placeholder submission nor an answer digest.
pub(super) enum Material {
    Awaiting(Checks),
    Ready(Experiment),
}

impl Material {
    pub fn contract(&self) -> &Contract {
        match self {
            Self::Awaiting(checks) => &checks.spec,
            Self::Ready(experiment) => &experiment.inputs.checks.spec,
        }
    }

    pub fn files(&self) -> Vec<(&'static str, &[u8])> {
        match self {
            Self::Awaiting(checks) => checks.files(),
            Self::Ready(experiment) => experiment.inputs.files(),
        }
    }

    pub fn digests(&self) -> BTreeMap<String, String> {
        digests(self.files())
    }

    pub fn identity(&self, plan: Option<&Plan>) -> Result<String, Error> {
        match plan {
            Some(plan) => Ok(plan.plan_id.clone()),
            None => Ok(digest(&serde_json::to_vec(&self.digests())?)),
        }
    }
}

fn digests(files: Vec<(&str, &[u8])>) -> BTreeMap<String, String> {
    files
        .into_iter()
        .map(|(name, bytes)| (name.to_owned(), digest(bytes)))
        .collect()
}

fn filename<'a>(role: &str, name: &'a str) -> Result<&'a str, Error> {
    if Path::new(name).file_name() != Some(name.as_ref()) {
        return Err(Error::Invalid(format!(
            "expected a single file name for {role}"
        )));
    }

    Ok(name)
}

impl Checks {
    fn files(&self) -> Vec<(&'static str, &[u8])> {
        vec![
            ("contract.json", &self.contract),
            ("evaluate.sh", &self.launcher),
            ("evaluator", &self.evaluator),
            ("baseline", &self.baseline),
        ]
    }

    pub fn load(mut load: impl FnMut(&str, &str) -> Result<Vec<u8>, Error>) -> Result<Self, Error> {
        let contract = load("contract.json", "contract.json")?;
        let spec: Contract = serde_json::from_slice(&contract)?;
        spec.validate()?;
        Ok(Self {
            launcher: load("evaluate.sh", "evaluate.sh")?,
            evaluator: load("evaluator", filename("evaluator", &spec.evaluator)?)?,
            baseline: load("baseline", filename("baseline", &spec.baseline)?)?,
            spec,
            contract,
        })
    }

    pub fn with_submission(
        self,
        submission: Vec<u8>,
        load_candidate: impl FnOnce(&str) -> Result<Vec<u8>, Error>,
    ) -> Result<Experiment, Error> {
        let proposal: Submission = serde_json::from_slice(&submission)?;

        if proposal.claim.trim().is_empty() {
            return Err(Error::Invalid("missing submission claim".into()));
        }

        let inputs = Inputs {
            submission,
            checks: self,
            candidate: load_candidate(filename("candidate", &proposal.candidate)?)?,
        };
        Ok(Experiment {
            inputs,
            claim: proposal.claim,
        })
    }
}

impl Experiment {
    pub fn load(submission: &Path, saved: bool) -> Result<Self, Error> {
        let root = parent(submission);
        Self::from_files(|role, name| {
            let file = if role == "submission.json" {
                submission.to_owned()
            } else {
                root.join(if saved { role } else { name })
            };
            read(&file, FILE_LIMIT)
        })
    }

    pub fn from_files(
        mut load: impl FnMut(&str, &str) -> Result<Vec<u8>, Error>,
    ) -> Result<Self, Error> {
        let submission = load("submission.json", "submission.json")?;
        Checks::load(&mut load)?.with_submission(submission, |name| load("candidate", name))
    }
}

impl Inputs {
    // Only execution needs a scratch copy. The published contract and the
    // frozen identity always cover the complete, approved set of inputs.
    pub fn for_probe(&self, probe: &str) -> Result<Self, Error> {
        let spec = investigation::project(&self.checks.spec, probe)?;
        Ok(Self {
            checks: Checks {
                contract: serde_json::to_vec(&spec)?,
                spec,
                launcher: self.checks.launcher.clone(),
                evaluator: self.checks.evaluator.clone(),
                baseline: self.checks.baseline.clone(),
            },
            submission: self.submission.clone(),
            candidate: self.candidate.clone(),
        })
    }

    fn files(&self) -> Vec<(&'static str, &[u8])> {
        let mut files = self.checks.files();
        files.push(("submission.json", &self.submission));
        files.push(("candidate", &self.candidate));
        files
    }

    pub fn digests(&self) -> BTreeMap<String, String> {
        digests(self.files())
    }
}

pub(super) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(super) fn read(path: &Path, max: usize) -> Result<Vec<u8>, Error> {
    let read_file = || {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let file = File::from(open(path, flags, Mode::empty())?);

        if !file.metadata()?.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }

        let mut bytes = Vec::new();
        file.take(max as u64 + 1).read_to_end(&mut bytes)?;

        if bytes.len() > max {
            return Err(io::Error::other("file size limit exceeded"));
        }

        Ok(bytes)
    };
    read_file().map_err(|err| Error::Invalid(format!("cannot read {}: {err}", path.display())))
}

pub(super) fn record_checksum(bytes: &[u8]) -> String {
    format!("{}  record.json\n", digest(bytes))
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorkerEvidence {
    pub run_id: String,
    pub deadline_unix_ms: u64,
    pub attempts: Vec<worker::Attempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_candidate_sha256: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InvestigationEvidence {
    pub run_id: String,
    pub started_unix_ms: u64,
    pub deadline_unix_ms: u64,
    pub approved_plan_id: String,
    pub closed: Option<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub research: Option<Box<investigation::research::Attempt>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<investigation::research::Attempt>,
    pub finding: investigation::Finding,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub synthesis: Option<investigation::synthesis::Checkpoint>,
}

impl InvestigationEvidence {
    pub fn research_attempts(&self) -> &[investigation::research::Attempt] {
        self.research
            .as_deref()
            .map_or(&self.turns, std::slice::from_ref)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    version: u32,
    pub tho: String,
    deadline_seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<WorkerEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub investigation: Option<InvestigationEvidence>,
    #[serde(deserialize_with = "unique::map")]
    input_sha256: BTreeMap<String, String>,
    pub attempts: Vec<Attempt>,
    pub verdict: Verdict,
    pub limitations: String,
}

impl Record {
    pub fn parent_attempt(&self, step: Step) -> Option<&str> {
        self.attempts.iter().find(|a| a.step == step)?.id.as_deref()
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Attempt {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    probe: Option<String>,
    step: Step,
    command: [String; 3],
    elapsed_ms: u64,
    status: Status,
    stdout_sha256: String,
    stderr_sha256: String,
}

impl Attempt {
    pub fn recorded(
        step: Step,
        elapsed_ms: u64,
        capture: &Capture,
        admission: Option<(&str, u64)>,
        probe: Option<&str>,
    ) -> Self {
        Self {
            id: admission.map(|(id, _)| id.to_owned()),
            started_unix_ms: admission.map(|(_, started)| started),
            probe: probe.map(str::to_owned),
            step,
            command: step.command().map(str::to_owned),
            elapsed_ms,
            status: capture.status.clone(),
            stdout_sha256: digest(&capture.stdout),
            stderr_sha256: digest(&capture.stderr),
        }
    }

    fn verify_probe<'a>(
        &'a self,
        record: &Record,
        ids: &mut BTreeSet<&'a str>,
    ) -> Result<(), Error> {
        let Some(evidence) = &record.investigation else {
            return if self.id.is_none() && self.probe.is_none() && self.started_unix_ms.is_none() {
                Ok(())
            } else {
                Err(Error::Invalid("unexpected investigation attempt".into()))
            };
        };
        let spec = record
            .plan
            .as_ref()
            .and_then(|p| p.effective.investigation.as_ref())
            .ok_or_else(|| Error::Invalid("missing investigation plan".into()))?;
        let probe = spec.probe(
            evidence.finding.selection.as_ref(),
            &evidence.finding.decisions,
            self.step,
        )?;
        let unique = self
            .id
            .as_deref()
            .is_some_and(|id| investigation::valid_attempt_id(id) && ids.insert(id));

        if !unique || self.probe.as_deref() != probe {
            return Err(Error::Invalid("inconsistent investigation attempt".into()));
        }

        Ok(())
    }

    fn capture(&self, root: &Path) -> Result<Capture, Error> {
        let step = self.step;

        if self.command != step.command() {
            return Err(Error::Invalid(format!(
                "unexpected command for {}",
                step.name()
            )));
        }

        let raw = |suffix: &str, expected: &str| {
            let name = format!("{}.{suffix}", step.name());
            let bytes = read(&root.join(&name), LIMIT)?;

            if digest(&bytes) != expected {
                return Err(Error::Invalid(format!("{name} checksum mismatch")));
            }

            Ok(bytes)
        };

        Ok(Capture {
            status: self.status.clone(),
            stdout: raw("stdout", &self.stdout_sha256)?,
            stderr: raw("stderr", &self.stderr_sha256)?,
        })
    }
}

pub(super) fn check_destination(out: &Path) -> Result<(), Error> {
    if out.file_name().is_none()
        || out.symlink_metadata().is_ok()
        || parent(out).join("record.sha256").try_exists()?
        || (parent(out).extension().is_some_and(|s| s == "tho")
            && parent(out).join("run.sqlite3").try_exists()?)
    {
        return Err(Error::Invalid(
            "choose a new output directory outside earlier bundles and recovery directories".into(),
        ));
    }

    Ok(())
}

// Render the exact bounded file set before touching the destination. The
// same bytes are used to recognize a rename whose acknowledgement was lost.
pub(super) struct Bundle {
    files: BTreeMap<String, Vec<u8>>,
    pub record: Record,
}

impl Bundle {
    pub fn new(inputs: &Inputs, build: &str, plan: Option<&Plan>) -> Self {
        let files = inputs
            .files()
            .into_iter()
            .map(|(name, bytes)| (name.to_owned(), bytes.to_vec()))
            .collect();
        let record = Record {
            version: if plan.is_some() { 2 } else { 1 },
            tho: build.to_owned(),
            deadline_seconds: plan::budget(plan).as_secs(),
            plan: plan.cloned(),
            worker: None,
            investigation: None,
            input_sha256: inputs.digests(),
            attempts: Vec::new(),
            verdict: Verdict::Unresolved,
            limitations: LIMITATIONS.into(),
        };
        Self { files, record }
    }

    pub fn include_worker(&mut self, evidence: WorkerEvidence) {
        self.record.version = self
            .record
            .plan
            .as_ref()
            .and_then(|p| p.effective.assignment.as_ref())
            .map_or(3, |a| a.runtime.evidence_version());
        self.record.worker = Some(evidence);
        self.record.limitations = worker_limitations(self.record.version).into();
    }

    pub fn include_investigation(&mut self, evidence: InvestigationEvidence) {
        let policy = self
            .record
            .plan
            .as_ref()
            .and_then(|p| p.effective.research());
        let format = investigation::research::Format::for_policy(policy);
        self.record.version = format.version;
        self.record.investigation = Some(evidence);
        self.record.limitations = investigation_limits(format).into();
    }

    pub fn append(
        &mut self,
        step: Step,
        elapsed_ms: u64,
        capture: &Capture,
        admission: Option<(&str, u64)>,
        probe: Option<&str>,
    ) {
        let mut save = |suffix: &str, bytes: &[u8]| {
            self.files
                .insert(format!("{}.{suffix}", step.name()), bytes.to_vec());
        };

        save("stdout", &capture.stdout);
        save("stderr", &capture.stderr);
        self.record.attempts.push(Attempt::recorded(
            step, elapsed_ms, capture, admission, probe,
        ));
    }

    pub fn seal(&mut self, report: String) -> Result<String, Error> {
        let mut bytes = serde_json::to_vec_pretty(&self.record)?;

        if (self.record.worker.is_some() || self.record.investigation.is_some())
            && bytes.len() >= FILE_LIMIT
        {
            // Binary worker diagnostics expand into arrays when indented.
            bytes = serde_json::to_vec(&self.record)?;
        }

        bytes.push(b'\n');

        if report.len() > FILE_LIMIT || bytes.len() > FILE_LIMIT {
            return Err(Error::Invalid("evidence exceeds the per-file limit".into()));
        }

        self.files.insert("report.txt".into(), report.into_bytes());
        self.files
            .insert("record.sha256".into(), record_checksum(&bytes).into_bytes());
        self.files.insert("record.json".into(), bytes);
        let hashes: BTreeMap<_, _> = self
            .files
            .iter()
            .map(|(name, bytes)| (name, digest(bytes)))
            .collect();
        Ok(digest(&serde_json::to_vec(&hashes)?))
    }

    pub fn matches(&self, out: &Path) -> Result<bool, Error> {
        if !out.symlink_metadata()?.is_dir() {
            return Ok(false);
        }

        let mut count = 0;

        for entry in out.read_dir()? {
            let name = entry?.file_name();
            let Some(expected) = name.to_str().and_then(|name| self.files.get(name)) else {
                return Ok(false);
            };

            if read(&out.join(name), FILE_LIMIT)? != *expected {
                return Ok(false);
            }

            count += 1;
        }

        Ok(count == self.files.len())
    }

    pub fn publish(&self, state: &Path, out: &Path) -> Result<(), Error> {
        let directory = super::private_dir(state)?;

        for (name, bytes) in &self.files {
            fs::write(directory.path().join(name), bytes)?;
        }

        // A concurrent writer that claimed even an empty directory wins.
        renameat_with(CWD, directory.path(), CWD, out, RenameFlags::NOREPLACE)
            .map_err(io::Error::from)?;
        let _ = directory.keep();
        Ok(())
    }
}

pub(super) struct Saved {
    pub experiment: Experiment,
    pub record: Record,
    pub observations: Vec<(Step, Capture)>,
    pub report: Vec<u8>,
}

impl Saved {
    pub fn open(root: &Path) -> Result<Self, Error> {
        let checksum = read(&root.join("record.sha256"), 128)?;
        let bytes = read(&root.join("record.json"), FILE_LIMIT)?;

        if checksum != record_checksum(&bytes).as_bytes() {
            return Err(Error::Invalid("record.json checksum mismatch".into()));
        }

        let record: Record = serde_json::from_slice(&bytes)?;
        Self::validate_format(&record)?;

        // serde also accepts structs as positional arrays. A research record
        // must expose the same named fields that verification interprets.
        if record.version >= 7
            && serde_json::from_slice::<serde_json::Value>(&bytes)?
                != serde_json::to_value(&record)?
        {
            return Err(Error::Invalid("unexpected research record shape".into()));
        }

        let experiment = Experiment::load(&root.join("submission.json"), true)?;
        let digests = experiment.inputs.digests();

        for (name, hash) in &digests {
            if record.input_sha256.get(name) != Some(hash) {
                return Err(Error::Invalid(format!("{name} checksum mismatch")));
            }
        }

        if digests.len() != record.input_sha256.len() {
            return Err(Error::Invalid("unexpected input in evidence record".into()));
        }

        if let Some(plan) = &record.plan {
            plan.verify(&digests)?;

            if let Some(spec) = &plan.effective.investigation {
                spec.validate(&experiment.inputs.checks.spec)?;
            }

            if let Some(evidence) = &record.worker {
                worker::verify(
                    &evidence.attempts,
                    plan,
                    evidence.deadline_unix_ms,
                    &digests,
                )?;
            }
        }

        let budget = plan::budget(record.plan.as_ref());

        if record.deadline_seconds != budget.as_secs() {
            return Err(Error::Invalid("invalid evidence record deadline".into()));
        }

        if let Some(evidence) = &record.investigation {
            investigation::verify_schedule(
                evidence.started_unix_ms,
                evidence.deadline_unix_ms,
                budget,
                record.attempts.iter().map(|a| (a.step, a.started_unix_ms)),
                evidence.research_attempts(),
            )?;
        }

        let observations = Self::captures(root, &record)?;
        let report = read(&root.join("report.txt"), FILE_LIMIT)?;
        Ok(Self {
            experiment,
            record,
            observations,
            report,
        })
    }

    fn validate_format(record: &Record) -> Result<(), Error> {
        let valid = match (record.version, &record.plan, &record.worker) {
            (1, None, None) => record.limitations == LIMITATIONS,
            (2, Some(plan), None) => {
                plan.effective.assignment.is_none() && record.limitations == LIMITATIONS
            }
            (version @ 3..=5, Some(plan), Some(evidence)) => {
                let task = plan
                    .effective
                    .assignment
                    .as_ref()
                    .ok_or_else(|| Error::Invalid("missing worker assignment".into()))?;
                let live = task.runtime.live().is_some();
                let authorized = match &evidence.approved_candidate_sha256 {
                    Some(hash) => live && record.input_sha256.get("candidate") == Some(hash),
                    // An expired or cancelled review can publish without
                    // ever admitting even the version check.
                    None => {
                        !live
                            || matches!(
                                record.attempts.as_slice(),
                                [Attempt {
                                    step: Step::Version,
                                    status: Status::Timeout | Status::Cancelled,
                                    elapsed_ms: 0,
                                    stdout_sha256,
                                    stderr_sha256,
                                    ..
                                }] if stdout_sha256 == &digest(&[]) && stderr_sha256 == stdout_sha256
                            )
                    }
                };
                authorized
                    && task.runtime.evidence_version() == version
                    && record.limitations == worker_limitations(version)
                    && worker::accepted(&evidence.attempts)
                    && super::service::run_id(Path::new(&evidence.run_id)).is_some()
            }
            (version @ 6..=investigation::research::ADAPTIVE, Some(plan), None) => {
                record.investigation.as_ref().is_some_and(|evidence| {
                    let format =
                        investigation::research::Format::for_policy(plan.effective.research());
                    format.version == version
                        && plan.plan_id == evidence.approved_plan_id
                        && super::service::run_id(Path::new(&evidence.run_id)).is_some()
                        && format.permits(
                            evidence.research.is_some(),
                            evidence.turns.len(),
                            !evidence.finding.decisions.is_empty(),
                            evidence.synthesis.is_some(),
                            true,
                        )
                        && record.limitations == investigation_limits(format)
                })
            }
            _ => false,
        };

        let spec = record
            .plan
            .as_ref()
            .and_then(|p| p.effective.investigation.as_ref());

        if !valid
            || record.attempts.len() > investigation::steps(spec).len()
            || spec.is_some() != matches!(record.version, 6..=investigation::research::ADAPTIVE)
            || record.investigation.is_some() != spec.is_some()
        {
            return Err(Error::Invalid(
                "unsupported or invalid evidence record".into(),
            ));
        }

        Ok(())
    }

    fn captures(root: &Path, record: &Record) -> Result<Vec<(Step, Capture)>, Error> {
        let mut observations = Vec::new();
        let mut ids = BTreeSet::new();

        if let Some(attempt) = record
            .investigation
            .as_ref()
            .and_then(|e| e.synthesis.as_ref()?.attempt())
        {
            ids.insert(attempt.id.as_str());
        }

        for turn in record
            .investigation
            .iter()
            .flat_map(InvestigationEvidence::research_attempts)
        {
            if turn.completion.is_none() || !ids.insert(turn.id.as_str()) {
                return Err(Error::Invalid(
                    "unsettled or duplicate worker in published record".into(),
                ));
            }
        }

        for attempt in &record.attempts {
            attempt.verify_probe(record, &mut ids)?;
            observations.push((attempt.step, attempt.capture(root)?));
        }

        Ok(observations)
    }
}
