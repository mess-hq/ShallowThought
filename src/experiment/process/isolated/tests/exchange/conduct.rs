//! One exchange from its first dispatch to a saved file and a screen, over any
//! backend. Whatever fails on the way, what was observed is kept and shown.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use tempfile::TempDir;

use super::assignment::{CONTROLS, freeze};
use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::escape::{diagnostic, displayed};
use crate::experiment::execution::Mode;

const FILE: &str = "exchange.json";

/// Carry out one exchange and save it in `dir`. What was observed reaches
/// `out` with its digest before anything that may still fail.
pub(super) fn conduct<B: Backend>(
    mut host: Host<B>,
    mut root: TempDir,
    program: &str,
    dir: &Path,
    out: &Path,
) -> Result<Reopened, Failed> {
    // Where to look for a survivor. This never becomes part of the evidence.
    let left = format!("Left in place   {}\n", root.path().display());
    let program = (program, host.source.as_str());
    let evidence = freeze(&CONTROLS, host.selection(), program, "exchange")?;
    // The runner keeps its files after an uncertain ending. They lie in `root`,
    // which must not take them away, not even on a panic.
    root.disable_cleanup(true);
    let result = host.exchange(evidence, &mut Ledger::default());
    let blocked = host.runner.blocked().is_some();
    root.disable_cleanup(blocked);
    let mut screen = String::new();

    if blocked {
        screen.push_str(&left);
        fs::write(out, displayed(&screen))?;
    }

    let mut exchange = result?;
    let trusted = digest(&exchange.bytes);
    fs::write(dir.join(FILE), &exchange.bytes)?;
    let saved = serde_json::from_slice(&exchange.bytes)?;
    screen.push_str(heading(&exchange.live, host.selection().mode));
    screen.push_str("\n\n");
    screen.push_str(&report(&exchange.live, &saved, &trusted));
    fs::write(out, displayed(&screen))?;

    let disposed = std::mem::replace(&mut exchange.disposed, Ok(()));
    let reopened = Reopened::from(host, exchange);
    // The runner is gone and has tried once more to remove what it held.
    let released = if blocked { Ok(()) } else { root.close() };

    if released.is_err() {
        fs::write(out, displayed(&(left + &screen)))?;
    }

    match disposed.and(released) {
        Ok(()) => Ok(reopened),
        Err(e) => Err(Failed::Disposal(isolated::describe(&e))),
    }
}

fn heading(replay: &Replay, mode: Mode) -> &'static str {
    let reached = attempts(replay).any(|a| a.runner().is_some_and(|r| r.boundary.is_some()));

    match (reached, mode) {
        (false, _) => "Unavailable on this host. The reviewed program was neither built nor run.",
        (true, Mode::Isolated) => "Executed on this host inside the isolation boundary.",
        (true, _) => "Executed on this host without isolation.",
    }
}

/// Say what kept the first unfinished attempt from a clean end.
pub(super) fn verified(replay: &Replay) -> Result<(), Failed> {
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

pub(super) fn attempts(replay: &Replay) -> impl Iterator<Item = &Activity> {
    replay.observations[&finding(replay).program].attempts()
}

/// The digest of every record, then what a researcher reads.
pub(super) fn report(replay: &Replay, saved: &Value, trusted: &str) -> String {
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
            diagnostic(&record.attempt, 128),
            record.elapsed_ms,
            sha256.as_str().unwrap_or("missing"),
        ));
    }

    let reproduce = format!("examples/isolated-runner/exchange.sh replay FILE {trusted}");
    format!("{out}\n{}", render("exchange", replay, &reproduce))
}

#[test]
fn only_an_uncertain_ending_leaves_its_files_in_place() {
    for stuck in [true, false] {
        let (host, root) = Host::simulated(&assignment::correct());
        host.runner.backend().stuck.set(stuck);
        let parent = root.path().to_owned();
        let to = tempfile::tempdir().unwrap();
        let out = to.path().join("screen");
        let reopened = conduct(host, root, "double", to.path(), &out).unwrap();
        let build = attempts(&reopened.replays[0]).next().unwrap();
        let retained = build.runner().unwrap().retained.as_ref();
        assert_eq!(retained.is_some_and(|dir| parent.join(dir).is_dir()), stuck);
        assert_eq!(parent.exists(), stuck);
        let screen = fs::read_to_string(out).unwrap();
        assert_eq!(screen.contains(parent.to_str().unwrap()), stuck, "{screen}");

        if stuck {
            fs::remove_dir_all(parent).unwrap();
        }
    }
}

#[test]
fn a_failed_disposal_hides_neither_the_decision_nor_its_digest() {
    let (host, root) = Host::simulated(&assignment::correct());
    let home = host.runner.home().to_owned();
    let parent = root.path().to_owned();

    // Whatever holds the sealed program.
    let sealed = move || {
        let mut entries = fs::read_dir(&home).unwrap().map(|e| e.unwrap().path());
        entries.find(|dir| dir.join("artifact").exists())
    };

    let set_mode = |dir: &Path, mode| {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    };

    let while_running = sealed.clone();
    host.hook(move |event| {
        if matches!(event, Event::Output(_))
            && let Some(dir) = while_running()
        {
            set_mode(&dir, 0o500);
        }
    });

    let to = tempfile::tempdir().unwrap();
    let out = to.path().join("screen");
    let error = conduct(host, root, "double", to.path(), &out)
        .err()
        .unwrap();
    assert!(matches!(error, Failed::Disposal(_)));
    let shown = error.to_string();
    assert!(!shown.contains(parent.to_str().unwrap()), "{shown}");

    let screen = fs::read_to_string(out).unwrap();
    let trusted = digest(&fs::read(to.path().join(FILE)).unwrap());
    assert!(screen.starts_with(&format!("Left in place   {}\n", parent.display())));
    assert!(screen.contains("PASSED THE LISTED CONTROLS · 2/2") && screen.contains(&trusted));
    set_mode(&sealed().unwrap(), 0o700);
    fs::remove_dir_all(parent).unwrap();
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
