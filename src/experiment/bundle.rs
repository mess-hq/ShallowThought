//! A flat bundle with fixed file roles. Recorded strings are never treated as
//! executable commands or as paths to follow during replay.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use rustix::fs::{CWD, Mode, OFlags, RenameFlags, open, renameat_with};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::Error;
use super::evaluate::{Contract, Step, Verdict};
use super::process::{BUDGET, Capture, LIMIT, Status};

pub(super) const FILE_LIMIT: usize = 1024 * 1024;
const LIMITATIONS: &str = "Trusted local code. No sandbox or memory limit supplied by tho. Correctness covers only the specified cases. Timings do not establish a speedup.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    candidate: String,
    claim: String,
}

#[derive(Debug)]
pub(super) struct Inputs {
    submission: Vec<u8>,
    pub contract: Vec<u8>,
    pub launcher: Vec<u8>,
    pub evaluator: Vec<u8>,
    pub baseline: Vec<u8>,
    pub candidate: Vec<u8>,
}

#[derive(Debug)]
pub(super) struct Experiment {
    pub inputs: Inputs,
    pub claim: String,
    pub contract: Contract,
}

impl Experiment {
    pub fn load(submission: &Path, saved: bool) -> Result<Self, Error> {
        let root = parent(submission);
        let submission = read(submission, FILE_LIMIT)?;
        let contract = read(&root.join("contract.json"), FILE_LIMIT)?;
        let proposal: Submission = serde_json::from_slice(&submission)?;
        let spec: Contract = serde_json::from_slice(&contract)?;
        spec.validate()?;
        if proposal.claim.trim().is_empty() {
            return Err(Error::Invalid("missing submission claim".into()));
        }
        let source = |name: &str, role: &str| {
            if Path::new(name).file_name() != Some(name.as_ref()) {
                return Err(Error::Invalid(format!(
                    "expected a single file name for {role}"
                )));
            }
            read(&root.join(if saved { role } else { name }), FILE_LIMIT)
        };
        let inputs = Inputs {
            submission,
            contract,
            launcher: read(&root.join("evaluate.sh"), FILE_LIMIT)?,
            evaluator: source(&spec.evaluator, "evaluator")?,
            baseline: source(&spec.baseline, "baseline")?,
            candidate: source(&proposal.candidate, "candidate")?,
        };
        Ok(Self {
            inputs,
            claim: proposal.claim,
            contract: spec,
        })
    }
}

impl Inputs {
    fn files(&self) -> [(&'static str, &[u8]); 6] {
        [
            ("submission.json", &self.submission),
            ("contract.json", &self.contract),
            ("evaluate.sh", &self.launcher),
            ("evaluator", &self.evaluator),
            ("baseline", &self.baseline),
            ("candidate", &self.candidate),
        ]
    }

    fn digests(&self) -> BTreeMap<String, String> {
        self.files()
            .into_iter()
            .map(|(name, bytes)| (name.to_owned(), digest(bytes)))
            .collect()
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn read(path: &Path, max: usize) -> Result<Vec<u8>, Error> {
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

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    version: u32,
    pub tho: String,
    deadline_seconds: u64,
    input_sha256: BTreeMap<String, String>,
    attempts: Vec<Attempt>,
    pub verdict: Verdict,
    pub limitations: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    step: Step,
    command: [String; 3],
    elapsed_ms: u64,
    status: Status,
    stdout_sha256: String,
    stderr_sha256: String,
}

pub(super) struct Staging {
    directory: TempDir,
    pub record: Record,
}

impl Staging {
    pub fn freeze(out: &Path, inputs: &Inputs, build: &str) -> Result<Self, Error> {
        if out.file_name().is_none()
            || out.try_exists()?
            || parent(out).join("record.sha256").exists()
        {
            return Err(Error::Invalid(
                "choose a new output directory outside earlier bundles".into(),
            ));
        }
        let directory = super::private_dir(parent(out))?;
        for (name, bytes) in inputs.files() {
            fs::write(directory.path().join(name), bytes)?;
        }
        let record = Record {
            version: 1,
            tho: build.to_owned(),
            deadline_seconds: BUDGET.as_secs(),
            input_sha256: inputs.digests(),
            attempts: Vec::new(),
            verdict: Verdict::Unresolved,
            limitations: LIMITATIONS.into(),
        };
        Ok(Self { directory, record })
    }

    pub fn append(&mut self, step: Step, elapsed_ms: u64, capture: &Capture) -> Result<(), Error> {
        let save = |suffix: &str, bytes: &[u8]| -> io::Result<String> {
            fs::write(
                self.directory
                    .path()
                    .join(format!("{}.{suffix}", step.name())),
                bytes,
            )?;
            Ok(digest(bytes))
        };
        self.record.attempts.push(Attempt {
            step,
            command: step.command().map(str::to_owned),
            elapsed_ms,
            status: capture.status.clone(),
            stdout_sha256: save("stdout", &capture.stdout)?,
            stderr_sha256: save("stderr", &capture.stderr)?,
        });
        Ok(())
    }

    pub fn publish(self, out: &Path, report: &str) -> Result<(), Error> {
        let root = self.directory.path();
        let mut bytes = serde_json::to_vec_pretty(&self.record)?;
        bytes.push(b'\n');
        if report.len() > FILE_LIMIT || bytes.len() > FILE_LIMIT {
            return Err(Error::Invalid("evidence exceeds the per-file limit".into()));
        }
        fs::write(root.join("report.txt"), report)?;
        fs::write(root.join("record.json"), &bytes)?;
        fs::write(root.join("record.sha256"), record_checksum(&bytes))?;
        // A reader sees the entire bundle at once. A concurrent writer that
        // claimed the destination first wins, even if it created an empty dir.
        renameat_with(CWD, root, CWD, out, RenameFlags::NOREPLACE).map_err(io::Error::from)?;
        let _ = self.directory.keep();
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
        if record.version != 1
            || record.deadline_seconds != BUDGET.as_secs()
            || record.limitations != LIMITATIONS
            || record.attempts.len() > 5
        {
            return Err(Error::Invalid(
                "unsupported or invalid evidence record".into(),
            ));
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
        let mut observations = Vec::new();
        for attempt in &record.attempts {
            let step = attempt.step;
            if attempt.command != step.command() {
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
            observations.push((
                step,
                Capture {
                    status: attempt.status.clone(),
                    stdout: raw("stdout", &attempt.stdout_sha256)?,
                    stderr: raw("stderr", &attempt.stderr_sha256)?,
                },
            ));
        }
        let report = read(&root.join("report.txt"), FILE_LIMIT)?;
        Ok(Self {
            experiment,
            record,
            observations,
            report,
        })
    }
}
