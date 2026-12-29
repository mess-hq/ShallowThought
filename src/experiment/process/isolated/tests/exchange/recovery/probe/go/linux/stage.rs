//! Explicit, trusted, unmeasured preparation. The candidate is inert. The
//! observer only reads the staged tree and a separately supplied selection.

use std::os::unix::fs::MetadataExt;

use super::*;

use crate::experiment::process::go::linux::stage::{self as trusted_stage, DISTRIBUTION, protect};

pub(super) fn private(lab: &Path) -> Result<PathBuf> {
    Ok(crate::experiment::process::go::workspace::private(lab)?)
}

pub(in super::super) fn prepare(lab: &Path, trusted: &str, fixture: Fixture) -> Result<String> {
    let lab = private(lab)?;

    // Check the proposed delegation before unpacking anything. Observation
    // will still need a new unit, fresh checks and a separate selection.
    if fixture == Fixture::Output {
        let (checks, _) = capabilities();

        for reason in checks.missing() {
            println!("BLOCKED · {reason} · 0 workload starts");
        }

        ensure(checks.missing().is_empty() && rustix::param::page_size() as u64 == PAGE)?;
    }

    ensure(fixture.reviewed())?;
    trusted_stage::prepare(&lab, trusted)?;
    let (candidate, _) = identify(&lab, trusted, fixture)?;
    ensure(candidate.valid())?;
    let bytes = serde_json::to_vec(&candidate)?;
    let mut file = fs::File::create_new(lab.join("candidate.json"))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::File::open(&lab)?.sync_all()?;
    Ok(format!(
        "Candidate only · no observation authorized · 0 workload starts\nCandidate SHA-256 {}\nPolicy SHA-256 {}\nExecutable SHA-256 {}\nRevision {}\n",
        digest(&bytes),
        hash(&candidate.policy)?,
        candidate.build.executable_sha256,
        candidate.build.revision
    ))
}

fn identify(lab: &Path, distribution: &str, fixture: Fixture) -> Result<(Candidate, Toolchain)> {
    ensure(rustix::param::page_size() as u64 == PAGE)?;
    let root = lab.join("tools");
    protect(&root, false)?;
    let tools = Toolchain::open(&root)?;
    // Keep the guest identifier and private paths out of portable evidence.
    // A second directory with copied tools is not the selected lab.
    let machine = fs::read_to_string("/etc/machine-id")?;
    let id = machine.trim();
    ensure(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let meta = fs::metadata(lab)?;
    let instance_sha256 = hash(&("st-go-lab-v1", id, meta.dev(), meta.ino(), lab))?;
    let candidate = Candidate {
        instance_sha256,
        build: probe::build()?,
        kernel: fs::read_to_string("/proc/sys/kernel/osrelease")?
            .trim()
            .into(),
        arch: std::env::consts::ARCH.into(),
        distribution_sha256: distribution.into(),
        toolchain: tools.identity().into(),
        importcfg: Product::of_bytes(tools.imports()?.as_bytes()),
        files: tools.inventory().clone(),
        policy: fixture.policy(),
    };
    Ok((candidate, tools))
}

pub(super) fn selected(
    lab: &Path,
    trusted: &str,
    fixture: Fixture,
) -> Result<(Selection, Candidate, Toolchain)> {
    let lab = private(lab)?;
    let raw = read(&lab.join("selection.json"))?;
    ensure(digest(&raw) == trusted)?;
    let selection: Selection = serde_json::from_slice(&raw)?;
    ensure(hash(&selection)? == trusted && valid_hash(&selection.observation))?;
    let listing = read(&lab.join("candidate.json"))?;
    ensure(selection.candidate_sha256 == digest(&listing))?;
    let candidate: Candidate = serde_json::from_slice(&listing)?;
    ensure(
        candidate.valid()
            && candidate.policy.fixture() == fixture
            && selection.candidate_sha256 == hash(&candidate)?
            && selection.executable_sha256 == candidate.build.executable_sha256
            && selection.revision == candidate.build.revision
            && selection.policy_sha256 == hash(&candidate.policy)?,
    )?;
    ensure(fs::symlink_metadata(lab.join(DISTRIBUTION))?.is_file())?;
    let distribution = file_sha256(&lab.join(DISTRIBUTION))?;
    let (actual, tools) = identify(&lab, &distribution, fixture)?;
    ensure(candidate == actual)?;
    Ok((selection, candidate, tools))
}
