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
use super::conduct::{attempts, conduct, report, verified};
use super::*;
use crate::experiment::escape::{diagnostic, displayed};
use crate::experiment::execution::Mode;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use crate::experiment::execution::Phase;

/// Where the boundary has been demonstrated. The pins name no system build,
/// because the policy text stays the same when its meaning changes.
const SYSTEM: &str = "macOS build 25G342";

/// One exchange as it was observed there, for every host that cannot run it.
pub(super) const RECORDED: &[u8] =
    include_bytes!("../../../../../../examples/isolated-runner/recorded/exchange.json");
const RECORDED_SHA256: &str = "a22606016e101dcaa61e0a1254595f73f543324b336e3afc27ded8361db5dfb2";

/// The same exchange as `tho-isolated-1` observed it.
pub(super) const EARLIER: &[u8] = include_bytes!("saved/isolated-1.json");
const EARLIER_SHA256: &str = "baf4ca60353895fe5fa01dcbb0a6319611828a2b1aa25dede3a6bc2f4a8d71a2";

/// A test prints its error with `Debug`. This one reads like a sentence.
struct Shown(Failed);

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An error can quote a file, and no file may drive a terminal or add
        // a line that looks like another message.
        f.write_str(&diagnostic(&self.0.to_string(), 2048))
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
pub(super) fn reopen(bytes: &[u8], trusted: &str) -> Result<String, Failed> {
    let replay = replay(bytes, trusted)?;

    // The first version of the bundle holds no observations at all.
    if replay.observations.len() != 1 {
        return Err(Failed::Programs);
    }

    let saved = serde_json::from_slice(bytes)?;
    let report = report(&replay, &saved, trusted, true);
    Ok(displayed(&format!(
        "Replayed offline. Nothing was launched.\n\n{report}"
    )))
}

fn observe(dir: &Path, out: &Path) -> Result<(), Failed> {
    // Say so before the preparation, which takes a while.
    if dir.try_exists()? {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
    }

    let (host, root) = host()?;
    fs::create_dir(dir)?;
    let source = host.source.clone();
    let reopened = conduct(host, root, "trial.go", dir, out)?;
    verified(&reopened.replays[0])?;

    for replay in &reopened.replays {
        passed(replay, &source);
        isolated(replay);
    }

    Ok(())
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
    // Longer than all three attempts may take, so that no limit is narrowed.
    let deadline = Instant::now() + Duration::from_secs(180);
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

/// A new runner version or policy must not disown what an older one saved.
#[test]
fn an_earlier_recording_keeps_its_decision() {
    let replay = replay(EARLIER, EARLIER_SHA256).unwrap();
    passed(&replay, TRIAL);

    for activity in attempts(&replay) {
        let record = recorded(activity);
        assert_eq!(record.runner, "tho-isolated-1");
        assert_ne!(record.policy, reviewed().pins.policy);
    }

    let screen = reopen(EARLIER, EARLIER_SHA256).unwrap();
    assert!(
        screen.contains("PASSED THE LISTED CONTROLS · 2/2"),
        "{screen}"
    );
}

/// They are public. The only paths belong to the system.
#[test]
fn a_recorded_exchange_names_no_private_path() {
    let mut texts = vec![];

    for (bytes, sha256) in [(RECORDED, RECORDED_SHA256), (EARLIER, EARLIER_SHA256)] {
        texts.push(String::from_utf8(bytes.into()).unwrap());

        for activity in attempts(&replay(bytes, sha256).unwrap()) {
            let record = recorded(activity);
            texts.push(String::from_utf8(record.stdout.clone()).unwrap());
            texts.push(String::from_utf8(record.stderr.clone()).unwrap());
        }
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
    assert!(matches!(verified(live), Err(Failed::Unverified(_))));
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
    const ESCAPE: &str = "\\u001b[2J\\nError: ";
    let (mut host, _root) = Host::simulated(&assignment::correct());
    let program = ("double\u{1b}[2J\nFAILED", &*assignment::correct());
    let evidence = freeze(&CONTROLS, host.selection(), program, "x\u{1b}[2J\nFAILED").unwrap();
    let bytes = host
        .exchange(evidence, &mut Ledger::default())
        .unwrap()
        .bytes;
    let screen = reopen(&bytes, &digest(&bytes)).unwrap();
    assert!(!screen.contains('\u{1b}') && screen.contains(r"x\u{1b}[2J\nFAILED-build"));
    // No line of the file's making stands above the decision.
    assert!(!screen.lines().any(|line| line.starts_with("FAILED")));
    assert!(screen.contains("\nexchange · double") && screen.contains("simulated"));

    let text = String::from_utf8(RECORDED.into()).unwrap();
    let odd = text.replacen(r#""recorded""#, &format!(r#""{ESCAPE}""#), 1);
    let error = reopen(odd.as_bytes(), &digest(odd.as_bytes())).unwrap_err();
    assert!(error.to_string().contains('\u{1b}'));
    let shown = format!("{:?}", Shown(error));
    assert!(!shown.contains(['\u{1b}', '\n']) && shown.contains(r"\u{1b}[2J\nError: "));
}

/// A case may have any name. None may end its row or start one of its own.
#[test]
fn a_case_id_stays_on_the_row_that_names_it() {
    let long = format!("d\n\t{}", "d".repeat(200));
    let [failed, lost, skipped] = ["a\nPASSED\tall", "b\nTrial\tb", "c\nBuild\tc"];
    let controls = [
        (failed, r#"{"n":0}"#, "fails"),
        (lost, r#"{"n":1}"#, "holds"),
        (skipped, r#"{"n":2}"#, "holds"),
        (&long, r#"{"n":3}"#, "holds"),
    ];
    let (mut host, _root) = Host::simulated(&assignment::zero_is_positive());
    // Two launches built the program and the third ran it once.
    host.lose(4);
    let exchange = host.submit(&controls, "x").unwrap();
    let reopened = Reopened::from(host, exchange);
    // The escapes count towards the 128 bytes that a label may take.
    let cut = format!(r"d\n\t{}…", "d".repeat(128 - r"d\n\t".len()));
    let rows = [
        r"Trial           a\nPASSED\tall · x-trial-1 · exit 0 · cleanup confirmed".into(),
        r"Incomplete      b\nTrial\tb · x-trial-2 · uncertain · cleanup unknown · ".into(),
        format!(r"Unstarted       c\nBuild\tc, {cut} · cleanup unknown after x-trial-2"),
        r"Decisive case   a\nPASSED\tall · 1 observation".into(),
    ];

    for replay in &reopened.replays {
        // Only the screen shortens a name.
        assert!(finding(replay).judgments.contains_key(&*long));
        assert_eq!(finding(replay).decisive.as_deref(), Some(failed));
        let screen = screen(replay);

        for row in &rows {
            let found = screen.lines().filter(|line| line.starts_with(row));
            assert_eq!(found.count(), 1, "{row}\n{screen}");
        }

        assert!(!screen.contains('\t'), "{screen}");
        assert!(!screen.lines().any(|line| line.starts_with("PASSED")));
    }
}

/// An earlier format of the bundle may hold several programs. An exchange has
/// one.
#[test]
fn evidence_of_several_programs_is_no_exchange() {
    let bytes =
        include_bytes!("../../../../../../examples/evaluator-controls/recorded/reversal.json");
    // Cut after the first program, with the assignment left byte for byte.
    let text = str::from_utf8(bytes).unwrap();
    let (frozen, programs) = text.split_once("\"programs\": [").unwrap();
    let (first, _) = programs.split_once("\n    },").unwrap();
    let single = format!("{frozen}\"programs\": [{first}\n    }}\n  ]\n}}\n");
    assert_eq!(
        replay(single.as_bytes(), &digest(single.as_bytes()))
            .unwrap()
            .findings
            .len(),
        1
    );

    for bytes in [&bytes[..], single.as_bytes()] {
        let error = reopen(bytes, &digest(bytes)).unwrap_err();
        assert!(matches!(error, Failed::Programs), "{error}");
    }
}
