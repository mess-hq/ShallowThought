//! The exchange with the reviewed Go program inside the real boundary, and
//! what anybody can check about it later without a runner. The script
//! `examples/isolated-runner/exchange.sh` leads here. Only `observe`
//! launches something, and it accepts no program.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use tempfile::TempDir;

use super::super::super::policy;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::super::demonstration::stage::{Watched, building, distribution, prepare, running};
use super::super::pins::reviewed;
use super::assignment::{CONTROLS, freeze};
use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::escape::displayed;
use crate::experiment::execution::Mode;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use crate::experiment::execution::Phase;

/// Where the boundary has been demonstrated. The pins name no system build,
/// because the policy text stays the same when its meaning changes.
const SYSTEM: &str = "macOS build 25G342";
const FILE: &str = "exchange.json";

/// One exchange as it was observed there, for every host that cannot run it.
const RECORDED: &[u8] =
    include_bytes!("../../../../../../examples/isolated-runner/recorded/exchange.json");
const RECORDED_SHA256: &str = "baf4ca60353895fe5fa01dcbb0a6319611828a2b1aa25dede3a6bc2f4a8d71a2";

/// A test prints its error with `Debug`. This one reads like a sentence.
struct Shown(Failed);

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An error can quote a file, and no file may drive a terminal.
        f.write_str(&displayed(&self.0.to_string()))
    }
}

#[test]
#[ignore = "use examples/isolated-runner/exchange.sh. Only `observe` launches the reviewed program"]
fn on_request() -> Result<(), Shown> {
    dispatch().map_err(Shown)
}

fn dispatch() -> Result<(), Failed> {
    let var = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let out = var("EXCHANGE_SCREEN").ok_or(Failed::Usage)?;
    let mode = var("EXCHANGE_MODE").ok_or(Failed::Usage)?;

    match (mode.to_str(), var("EXCHANGE_PATH"), var("EXCHANGE_SHA")) {
        (Some("check"), None, None) => Ok(fs::write(out, reopen(RECORDED, RECORDED_SHA256)?)?),
        (Some("observe"), Some(dir), None) => observe(Path::new(&dir), Path::new(&out)),
        (Some("replay"), Some(file), Some(sha256)) => {
            let trusted = sha256.to_str().ok_or(Failed::Usage)?;
            Ok(fs::write(out, reopen(&fs::read(file)?, trusted)?)?)
        }
        _ => Err(Failed::Usage),
    }
}

/// The decision from the file and its digest alone.
fn reopen(bytes: &[u8], trusted: &str) -> Result<String, Failed> {
    let replay = replay(bytes, trusted)?;
    let saved = serde_json::from_slice(bytes)?;
    let report = report(&replay, &saved, trusted);
    Ok(displayed(&format!(
        "Replayed offline. Nothing was launched.\n\n{report}"
    )))
}

fn observe(dir: &Path, out: &Path) -> Result<(), Failed> {
    fs::create_dir(dir)?;
    let made = host().inspect_err(|_| {
        // Nothing was saved, so the name can be used again.
        let _ = fs::remove_dir(dir);
    });
    let (mut host, mut root) = made?;
    let program = ("trial.go", host.source.as_str());
    let evidence = freeze(&CONTROLS, host.selection(), program, "exchange")?;
    let result = carry_out(&mut host, &mut root, evidence);
    let mut screen = String::new();

    if host.runner.blocked().is_some() {
        // For whoever has to look for a survivor. Never part of the evidence.
        screen = format!("Left in place   {}\n", root.path().display());
        fs::write(out, displayed(&screen))?;
    }

    let exchange = result?;
    let trusted = digest(&exchange.bytes);
    // Keep what was seen before anything else can go wrong.
    fs::write(dir.join(FILE), &exchange.bytes)?;

    let source = host.source.clone();
    let reopened = Reopened::from(host, exchange);
    let [live, _] = &reopened.replays;
    let reached = attempts(live).any(|a| a.runner().is_some_and(|r| r.boundary.is_some()));

    screen.push_str(if reached {
        "Executed on this host inside the isolation boundary.\n\n"
    } else {
        "Unavailable on this host. The reviewed program was neither built nor run.\n\n"
    });
    screen.push_str(&report(live, &reopened.saved, &trusted));
    fs::write(out, displayed(&screen))?;
    verified(live)?;

    for replay in &reopened.replays {
        passed(replay, &source);
        isolated(replay);
    }

    Ok(())
}

/// The runner keeps its files after an uncertain ending. They lie in `root`,
/// which must not take them away. Keep it on a panic as well.
fn carry_out<B: Backend>(
    host: &mut Host<B>,
    root: &mut TempDir,
    evidence: Evidence,
) -> Result<Exchange, Failed> {
    root.disable_cleanup(true);
    let result = host.exchange(evidence, &mut Ledger::default());
    root.disable_cleanup(host.runner.blocked().is_some());
    result
}

/// Name the attempt that kept the exchange from finishing.
fn verified(replay: &Replay) -> Result<(), Failed> {
    let unfinished = |a: &&Activity| !matches!(a, Activity::Recorded(r, _) if r.clean());

    match finding(replay).outcome() {
        Outcome::Passed => Ok(()),
        Outcome::Failed => Err(Failed::NotMet),
        Outcome::Incomplete => Err(Failed::Unverified(
            attempts(replay)
                .find(unfinished)
                .map(Activity::reason)
                .unwrap_or_default(),
        )),
    }
}

fn attempts(replay: &Replay) -> impl Iterator<Item = &Activity> {
    replay.observations[&finding(replay).program].attempts()
}

/// The reviewed program, pins and limits. Nobody can choose others.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn host() -> Result<(Host<Watched>, TempDir), Failed> {
    if distribution().is_none() {
        let missing = "the pinned Go release is not installed";
        return Err(Failed::Unverified(missing.into()));
    }

    let root = tempfile::tempdir()?;
    let toolchain = prepare(root.path());
    let reviewed = reviewed();
    let sources = reviewed.fixtures.into_values().collect();
    let runner = Runner::new(Watched::only_on(SYSTEM), toolchain, sources, root.path())?;
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut host = Host::over(runner, TRIAL, [building(), running()], deadline);
    // Select what was reviewed. Whatever is installed has to match it.
    host.pins = reviewed.pins;
    Ok((host, root))
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn host() -> Result<(Host<Missing>, TempDir), Failed> {
    let root = tempfile::tempdir()?;
    let control = isolated::Control {
        cancel: &AtomicBool::new(false),
        deadline: Instant::now() + Duration::from_secs(1),
    };
    // Nothing here could build the program, so there is no attempt to record.
    let refused = Missing.preflight(Phase::Build, root.path(), &control);
    Err(Failed::Unverified(
        refused.map(drop).unwrap_err().to_string(),
    ))
}

/// The digest of every record, then what a researcher reads.
fn report(replay: &Replay, saved: &Value, trusted: &str) -> String {
    let mut out = String::new();

    for activity in attempts(replay) {
        let Activity::Recorded(record, _) = activity else {
            continue;
        };
        let sha256 = &saved["captures"][&record.attempt]["recorded"]["sha256"];
        let peak = record.peak_bytes.map_or("unknown".into(), |peak| {
            format!("{:.1} MiB", peak as f64 / f64::from(1 << 20))
        });
        out.push_str(&format!(
            "{} · {} ms · {peak} peak · record SHA-256 {}\n",
            record.attempt,
            record.elapsed_ms,
            sha256.as_str().unwrap_or("missing"),
        ));
    }

    let reproduce = format!("examples/isolated-runner/exchange.sh replay FILE {trusted}");
    format!("{out}\n{}", render("isolated exchange", replay, &reproduce))
}

/// What only a real run can show: the reviewed identities, on the approved
/// system, with every control named and nothing narrowed or left behind.
#[track_caller]
fn isolated(replay: &Replay) {
    let reviewed = reviewed();
    assert_eq!(attempts(replay).count(), 3);

    for activity in attempts(replay) {
        let record = recorded(activity);
        let account = activity.runner().unwrap();
        let boundary = account.boundary.as_ref().unwrap();
        assert_eq!(record.mode, Mode::Isolated);
        assert_eq!(record.runner, reviewed.pins.runner);
        assert_eq!(record.toolchain, reviewed.pins.toolchain);
        assert_eq!(record.policy, reviewed.pins.policy);
        assert_eq!(record.source_sha256, reviewed.fixtures["trial.go"]);
        assert!(record.cpu_ms.is_some() && record.peak_bytes.is_some());
        assert_eq!(boundary.system.as_deref(), Some(SYSTEM));
        assert_eq!(boundary.controls, policy::controls());
        assert_eq!(account.effective, Some(record.limits));
        assert!(account.retained.is_none());
    }
}

#[test]
fn the_recorded_exchange_passes_without_a_runner() {
    let replay = replay(RECORDED, RECORDED_SHA256).unwrap();
    passed(&replay, TRIAL);
    isolated(&replay);
    let screen = reopen(RECORDED, RECORDED_SHA256).unwrap();
    assert!(screen.starts_with("Replayed offline. Nothing was launched."));
    assert!(screen.contains("Applied         as requested, to every program that was reached"));

    // The space in the second input reached the program and its scratch file.
    let runs = &replay.observations[&finding(&replay).program].runs;
    let written = [ZERO, ONE].map(|case| runs[case].runner().unwrap().scratch_bytes);
    assert_eq!(written, [Some(7), Some(8)]);

    let other = digest(b"another");
    let error = reopen(RECORDED, &other).unwrap_err();
    assert!(error.to_string().contains("trusted SHA-256"), "{error}");
}

/// It is public. The only paths belong to the system.
#[test]
fn the_recorded_exchange_names_no_private_path() {
    let replay = replay(RECORDED, RECORDED_SHA256).unwrap();
    let mut texts = vec![String::from_utf8(RECORDED.into()).unwrap()];

    for activity in attempts(&replay) {
        let record = recorded(activity);
        texts.push(String::from_utf8(record.stdout.clone()).unwrap());
        texts.push(String::from_utf8(record.stderr.clone()).unwrap());
    }

    for text in texts {
        let text = text
            .replace("/usr/bin/sandbox-exec", "")
            .replace("/usr/sbin/taskpolicy", "");
        assert!(!text.contains('/'), "{text}");
    }
}

/// An update can change what the policy means, so nothing may start before
/// somebody has demonstrated the boundary again.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn another_system_build_launches_nothing() {
    let bench = Bench::new(&[]);
    let toolchain = Toolchain::open(&bench.root.path().join("toolchain")).unwrap();
    let reviewed = [digest(TRIAL.as_bytes())].into();
    let backend = Watched::only_on("macOS build 0");
    let runner = Runner::new(backend, toolchain, reviewed, bench.root.path()).unwrap();
    let mut host = Host::over(runner, TRIAL, [bench.limits; 2], bench.deadline);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.runner.backend().launches.get(), 0);
    let live = &exchange.live;
    assert_eq!(finding(live).outcome(), Outcome::Incomplete);
    let screen = screen(live);

    for reason in [
        "unavailable · cleanup not_started",
        "the boundary was demonstrated on macOS build 0 and this is macOS build",
    ] {
        assert!(screen.contains(reason), "{screen}");
    }
}

/// Whoever supplies a file can also supply its digest. Escapes in it could
/// recolour or hide the lines that state the decision.
#[test]
fn a_file_cannot_drive_the_terminal() {
    const ESCAPE: &str = "\\u001b[2J";
    let (mut host, _root) = Host::simulated(&assignment::correct());
    let bytes = host.submit(&CONTROLS, "x\u{1b}[2J").unwrap().bytes;
    assert!(String::from_utf8_lossy(&bytes).contains(ESCAPE));
    let screen = reopen(&bytes, &digest(&bytes)).unwrap();
    assert!(!screen.contains('\u{1b}') && screen.contains(r"x\u{1b}[2J-build"));

    let text = String::from_utf8(RECORDED.into()).unwrap();
    let odd = text.replacen(r#""recorded""#, &format!(r#""{ESCAPE}""#), 1);
    let error = reopen(odd.as_bytes(), &digest(odd.as_bytes())).unwrap_err();
    assert!(error.to_string().contains('\u{1b}'));
    let shown = format!("{:?}", Shown(error));
    assert!(!shown.contains('\u{1b}') && shown.contains(r"\u{1b}[2J"));
}

#[test]
fn an_uncertain_ending_leaves_its_files_in_place() {
    let source = assignment::correct();
    let (mut host, mut root) = Host::simulated(&source);
    host.runner.backend().stuck.set(true);
    let evidence = freeze(&CONTROLS, host.selection(), ("double", &source), "x").unwrap();
    let exchange = carry_out(&mut host, &mut root, evidence).unwrap();
    let account = attempts(&exchange.live).next().unwrap().runner().unwrap();
    let left = root.path().join(account.retained.as_ref().unwrap());
    let parent = root.path().to_owned();
    drop((host, root));
    assert!(left.is_dir());
    fs::remove_dir_all(parent).unwrap();

    // Nothing stays behind otherwise.
    let (mut host, mut root) = Host::simulated(&source);
    let evidence = freeze(&CONTROLS, host.selection(), ("double", &source), "x").unwrap();
    carry_out(&mut host, &mut root, evidence).unwrap();
    let parent = root.path().to_owned();
    drop((host, root));
    assert!(!parent.exists());
}

#[test]
fn an_unfinished_exchange_names_the_attempt_that_stopped_it() {
    let (mut host, _root) = Host::simulated(&assignment::acting("answer; exit 3"));
    let live = host.submit(&CONTROLS, "x").unwrap().live;
    let error = verified(&live).unwrap_err().to_string();
    assert!(error.contains("unverified on this host. exit 3"), "{error}");

    let (mut host, _root) = Host::simulated(&assignment::zero_is_positive());
    let live = host.submit(&CONTROLS, "x").unwrap().live;
    assert!(matches!(verified(&live), Err(Failed::NotMet)));
}
