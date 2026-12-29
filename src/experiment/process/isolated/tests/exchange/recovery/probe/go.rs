//! Fixed Linux ARM64 exchange. Only the explicitly selected test can enter
//! the observer. A copied report and its independent digest confer no rights.

mod budget;
mod drive;
mod exercise;
mod fixture;
#[cfg(target_os = "linux")]
mod linux;
mod phase;
mod plan;
mod report;
mod tests;

use std::io::Read;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::super::{self as recovery, *};
use super::{Applied, Build, Exit, MemoryEvents, Readings, Sample};
use crate::experiment::execution::{Mode, valid_hash};
use crate::experiment::process::go::{
    Budget, Capture, CaptureStart, OutputRequest, Product, Reading, Row, Step, Stop, Trace,
};
use crate::experiment::process::isolated::toolchain::{self, file_sha256};
use drive::{Guard, Host, claim, save};
use fixture::*;
impl From<Fixture> for Trace {
    fn from(fixture: Fixture) -> Self {
        match fixture {
            Fixture::Trial => Self::Legacy,
            Fixture::Output => Self::Bounded,
        }
    }
}
use plan::*;
use report::{Report, inspect, replay_file};

const MAX_FILE: u64 = 4 << 20;
const PROGRESS: &str = "go-guard.json";
const FINAL: &str = "go-fixture.json";

fn ensure(condition: bool) -> Result<()> {
    condition.then_some(()).ok_or(Error::Damaged)
}

fn hash(data: &impl Serialize) -> Result<String> {
    Ok(digest(&serde_json::to_vec(data)?))
}

fn read(file: &Path) -> Result<Vec<u8>> {
    ensure(fs::symlink_metadata(file)?.is_file())?;
    let mut data = vec![];
    fs::File::open(file)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut data)?;
    ensure(data.len() as u64 <= MAX_FILE)?;
    Ok(data)
}

#[test]
#[ignore = "use examples/isolated-runner/go-fixture.sh"]
fn on_request() -> Result<()> {
    let Ok(action) = std::env::var("ST_GO_ACTION") else {
        return Ok(());
    };
    let dir = std::env::var_os("ST_GO_PATH").map(PathBuf::from);
    let sha = std::env::var("ST_GO_DIGEST").ok();

    let output = match (action.as_str(), dir.as_deref(), sha.as_deref()) {
        ("check", None, None) => exercise::check()?,
        ("check-output", None, None) => exercise::check_output()?,
        ("replay", Some(path), Some(trusted)) => replay_file(&read(path)?, trusted)?,
        ("verify-copy", Some(dir), Some(trusted)) => report::verify_copy(dir, trusted)?,
        ("inspect", Some(path), None) => inspect(path)?,
        #[cfg(target_os = "linux")]
        ("preflight", lab, pin) => linux::preflight(lab, pin, Fixture::Trial)?,
        #[cfg(target_os = "linux")]
        ("preflight-output", lab, pin) => linux::preflight(lab, pin, Fixture::Output)?,
        #[cfg(target_os = "linux")]
        ("prepare", Some(lab), Some(pin)) => linux::prepare(lab, pin, Fixture::Trial)?,
        #[cfg(target_os = "linux")]
        ("prepare-output", Some(lab), Some(pin)) => linux::prepare(lab, pin, Fixture::Output)?,
        #[cfg(target_os = "linux")]
        ("observe", Some(lab), Some(pin)) => linux::observe(lab, pin, Fixture::Trial)?,
        #[cfg(target_os = "linux")]
        ("observe-output", Some(lab), Some(pin)) => linux::observe(lab, pin, Fixture::Output)?,
        _ => {
            println!(
                "BLOCKED · Linux ARM64 and an explicit selection required · 0 workload starts"
            );
            return Err(Error::Lost);
        }
    };

    print!("{output}");
    Ok(())
}
