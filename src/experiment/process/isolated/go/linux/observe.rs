//! Fixed observation only. A separate Rust process owns the normal
//! build and three trials. Its parent is the independent subreaper and
//! can verify the guard after deliberately losing that owner.

mod view;
mod witness;

use super::*;
use crate::experiment::{controls::Request, service::HomeLock, store::now_ms};
use driver::{Driver, Purpose, Start};
use observation::{FIXTURE, LIMITED, NORMAL, Plan, Report, View};
use serde::de::DeserializeOwned;
pub(super) use view::descriptor;

fn location() -> Result<(HomeLock, PathBuf)> {
    let home = std::env::var_os("THO_HOME").ok_or(Error::Lost)?;
    let home = Path::new(&home);
    let lab = workspace::lab(home)?;
    let lock = HomeLock::acquire(home)
        .map_err(|_| Error::Lost)?
        .ok_or(Error::Lost)?;
    ensure(!cfg!(debug_assertions) && lock.current() && source(&lab).is_ok())?;
    Ok((lock, lab))
}

fn source(lab: &Path) -> Result<String> {
    let path = lab.join("qualification.go");
    let meta = fs::symlink_metadata(&path)?;
    ensure(meta.is_file() && meta.len() <= 16384)?;
    let source = fs::read_to_string(path)?;
    ensure(digest(source.as_bytes()) == FIXTURE)?;
    Ok(source)
}

pub(in crate::experiment::process::isolated::go) fn prepare(trusted: &str) -> Result<String> {
    let (_lock, lab) = location()?;
    stage::prepare(&lab, trusted)?;
    let (candidate, tools, _) = install::identify(&lab, trusted)?;
    let plan = Plan {
        version: 1,
        candidate,
        fixture_sha256: FIXTURE.into(),
        tools: tools.inventory().clone(),
        cumulative_cpu_ms: observation::lowered().build.cpu_ms.get(),
        starts: 7,
    };
    save(&lab, &plan)
}

/// Re-identify a private copy of the previous release's tools. No staging
/// command or preflight runs here. Refuse to touch an existing selection.
pub(in crate::experiment::process::isolated::go) fn reuse(pin: &str) -> Result<String> {
    let (lock, lab) = location()?;
    ensure(!rustix::process::geteuid().is_root() && fs::read_dir(&lab)?.count() == 4)?;
    let prior = observation::selected(&lab.join("prior.json"), pin)?;
    let archive = lab.join(stage::DISTRIBUTION);
    let trusted = &prior.candidate.distribution_sha256;
    ensure(fs::symlink_metadata(&archive)?.is_file() && file_sha256(&archive)? == *trusted)?;
    let (candidate, tools, _) = install::identify(&lab, trusted)?;
    let plan = prior.for_release(candidate, tools.inventory())?;
    ensure(lock.current())?;
    save(&lab, &plan)
}

fn save(lab: &Path, plan: &Plan) -> Result<String> {
    let sha = plan.check()?;
    ensure(channel::reserve(lab, "candidate.json", plan)? == sha)?;
    plan.description()
}

pub(in crate::experiment::process::isolated::go) fn observe(
    pin: &str,
    cancel: &AtomicBool,
) -> Result<String> {
    let (lock, lab) = location()?;
    let plan: Plan = read(&lab, "candidate.json")?;
    ensure(plan.check()? == pin && file_sha256(&lab.join("candidate.json"))? == pin)?;
    let issued_ms = now_ms().map_err(|_| Error::Lost)?;
    let issued_tick = tick_us();
    // A failed preflight also spends this selection.
    channel::reserve(&lab, "spent.json", &(pin, issued_ms, issued_tick))?;
    let (preflight, parent) = install::preflight(Some(&lab))?;
    let candidate = &plan.candidate;
    let (actual, _, _) = install::identify(&lab, &candidate.distribution_sha256)?;
    ensure(actual == *candidate && lock.current() && !cancel.load(Ordering::Acquire))?;
    channel::subreaper()?;
    let mut start = Start {
        candidate: actual,
        claim: LIMITED.into(),
        issued_ms,
        issued_tick,
        purpose: Purpose::Cumulative,
    };
    let mut lower = Driver::new(lab.clone(), start.clone(), cancel);
    let limited = build(&lab, &mut lower, LIMITED)?;
    let closed = lower.finish()?;
    channel::reserve(&lab, "cumulative-exit.json", &closed)?;
    observation::cumulative(candidate, &limited, &closed)?;
    ensure(!cancel.load(Ordering::Acquire) && lock.current())?;
    start.claim = NORMAL.into();
    start.purpose = Purpose::Observation;
    let (prefix, loss, witness) = witness::interrupt(&lab, &parent, &start, &limited, cancel)?;
    channel::reserve(&lab, "witness.json", &witness)?;
    start.since()?;
    let report = Report {
        plan,
        approved: pin.into(),
        mode: crate::experiment::execution::Mode::ReviewedFixture,
        preflight,
        limited,
        closed,
        build: prefix.build,
        outside: prefix.outside,
        view: prefix.view,
        output: prefix.output,
        loss,
        witness,
    };
    let sha = channel::reserve(&lab, "report.json", &report)?;
    observation::replay(&lab.join("report.json"), &sha)?;
    Ok(format!(
        "Fixed observation complete · 7 starts · pending independent review\nPin before transfer · report SHA-256 {sha}\nKeep the private original. Two cold guest reads and one Mac read are still required."
    ))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Prefix {
    guard: i32,
    build: Row,
    outside: View,
    view: Row,
    output: Row,
}

pub(in crate::experiment::process::isolated::go) fn owner(cancel: &AtomicBool) -> Result<String> {
    let socket = channel::parent(false)?;
    let start: Start = channel::receive(&socket)?;
    ensure(start.purpose == Purpose::Observation && start.claim == NORMAL)?;
    let lab = std::env::current_dir()?;
    let mut driver = Driver::new(lab.clone(), start.clone(), cancel);
    let c = &start.candidate;
    let build = build(&lab, &mut driver, NORMAL)?;
    let artifact = observation::built(c, &build)?;
    ensure(timer::connected(&socket))?;
    let (outside, view) = view::exercise(&lab, &mut driver, &artifact)?;
    observation::permitted(c, &artifact, &outside, &view)?;
    ensure(timer::connected(&socket))?;
    let output = trial(&mut driver, &artifact, 3, observation::OVERFLOW)?;
    observation::live(c, &artifact, &output)?;
    let prefix = Prefix {
        guard: driver.pid()?,
        build,
        outside,
        view,
        output,
    };
    channel::send(&socket, &prefix)?;
    ensure(channel::receive(&socket)?)?;
    // Only an external interruption while the trial is alive is evidence.
    trial(&mut driver, &artifact, 4, observation::OWNER)?;
    Err(Error::Held)
}

fn build(lab: &Path, driver: &mut Driver<'_>, claim: &str) -> Result<Row> {
    let request = Request {
        attempt: &format!("{claim}-1"),
        source_sha256: FIXTURE,
        input_sha256: None,
        artifact: None,
    };
    driver.dispatch(request, &source(lab)?, &mut |_| Ok(()))
}

fn trial(driver: &mut Driver<'_>, artifact: &str, index: usize, bytes: &str) -> Result<Row> {
    let request = Request {
        attempt: &format!("{NORMAL}-{index}"),
        source_sha256: FIXTURE,
        input_sha256: Some(&digest(bytes.as_bytes())),
        artifact: Some(artifact),
    };
    driver.dispatch(request, bytes, &mut |_| Ok(()))
}

fn read<T: DeserializeOwned>(dir: &Path, name: &str) -> Result<T> {
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path)?;
    ensure(meta.is_file() && meta.len() <= 1 << 20)?;
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
