//! ST.2j.2d. Only the opt-in Linux observer can launch the pressure fixture.
//! The portable reader has no recovery authority, even over a verified report.

mod evidence;
#[cfg(target_os = "linux")]
mod fixture;
#[cfg(target_os = "linux")]
mod linux;
mod preflight;
mod receipt;
mod tests;

use std::io::Read;
#[cfg(target_os = "linux")]
use std::os::unix::fs::DirBuilderExt;

#[cfg(target_os = "linux")]
use super::{Arc, Write, now_ms, private_dir};
use super::{
    CONTROLS, Error, Fact, Limits, Path, Result, Snapshot, Writer, assignment, controls, digest,
    fs, io, journal,
};
use evidence::*;
#[cfg(target_os = "linux")]
use linux::preflight as inspect;
use preflight::Readings;
pub(super) use receipt::Completion;

const RECORDED: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/isolated-runner/recorded/owner-loss.json"
));
const TRUSTED: &str = "0d740e55bbec8e596de38c2bf5c9d6e6ed3add0c7d98fe83126b78ec4ec535db";
const MAX_BYTES: u64 = 128 * 1024;

#[test]
#[ignore = "use examples/isolated-runner/owner-loss.sh"]
fn on_request() -> io::Result<()> {
    let var = |key| std::env::var_os(key).filter(|s| !s.is_empty());
    let Some(screen) = var("LOSS_SCREEN") else {
        return Ok(());
    };
    let mode = std::env::var("LOSS_MODE").unwrap_or_default();

    match (mode.as_str(), var("LOSS_PATH"), var("LOSS_SHA")) {
        ("preflight", None, None) => preflight(Path::new(&screen), &inspect()),
        ("check", None, None) => fs::write(screen, replay(RECORDED, TRUSTED)?),
        ("replay", Some(file), Some(sha)) => fs::write(
            screen,
            replay(&read(Path::new(&file))?, &sha.to_string_lossy())?,
        ),
        #[cfg(target_os = "linux")]
        ("observe", Some(dir), None) => observe(Path::new(&dir), Path::new(&screen)),
        _ => Err(io::Error::other("observe needs Linux. See owner-loss.sh")),
    }
}

#[cfg(not(target_os = "linux"))]
fn inspect() -> Readings {
    Readings::default()
}

fn preflight(screen: &Path, host: &Readings) -> io::Result<()> {
    fs::write(screen, host.screen())?;

    if !host.missing().is_empty() {
        return Err(io::Error::other("host prerequisites missing"));
    }

    Ok(())
}

fn read(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn replay(bytes: &[u8], trusted: &str) -> io::Result<String> {
    if bytes.len() as u64 > MAX_BYTES || digest(bytes) != trusted {
        return Err(io::Error::other("size or trusted SHA-256 mismatch"));
    }

    // This is the sole historical input. Its exact digest fixes the old
    // policy and fixture even after both change. It cannot reach v2 acceptance.
    if trusted == TRUSTED && bytes == RECORDED {
        return Ok("Offline replay · no workload launched\n\
                   Historical v1 · Linux 6.18.64 · x86_64 · cgroup v2 is read-only\n\
                   BLOCKED · 0 workload launches · resource bounds UNVERIFIED\n\
                   Saved evaluator execution remains ON HOLD.\n"
            .into());
    }

    let report: Report =
        serde_json::from_slice(bytes).map_err(|_| io::Error::other("invalid observation"))?;
    Ok(format!(
        "Offline replay · no workload launched\n{}",
        report.screen()?
    ))
}

#[cfg(target_os = "linux")]
fn observe(dir: &Path, screen: &Path) -> io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(dir)?;
    let report = linux::observe(&dir.canonicalize()?)?;
    let file = dir.join("owner-loss.json");
    let bytes = serde_json::to_vec_pretty(&report)?;
    let sha = digest(&bytes);
    let result = report.screen()?;
    fs::write(
        screen,
        "HOLD · evidence not yet verified on disk. Preserve the directory.\n",
    )?;
    let mut out = fs::File::create_new(&file)?;
    out.write_all(&bytes)?;
    out.sync_all()?;
    fs::File::open(dir)?.sync_all()?;
    replay(&read(&file)?, &sha)?;
    fs::write(screen, format!("{result}owner-loss.json · SHA-256 {sha}\n"))?;

    if !report.met() {
        return Err(io::Error::other("Linux resource bounds unverified"));
    }

    Ok(())
}
