//! One exchange from its first dispatch to a saved file and a screen, over any
//! backend. Once the checker has accepted it, no later failure hides it.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use tempfile::TempDir;

use super::assignment::{CONTROLS, freeze};
use super::observed::reopen;
use super::*;
use crate::experiment::controls::Outcome;
use crate::experiment::escape::{diagnostic, displayed};
use crate::experiment::execution::{Mode, valid_hash};

const FILE: &str = "exchange.json";

/// Carry out one exchange and save it in `dir`. An accepted one reaches `out`
/// with its digest even if it cannot be saved or cleaned up after. Only a
/// saved one comes with a way to replay it.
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
    let file = dir.join(FILE);
    let kept = save(&file, &exchange.bytes, &trusted);
    let saved = serde_json::from_slice(&exchange.bytes)?;
    screen.push_str(heading(&exchange.live, host.selection().mode));
    screen.push('\n');
    screen.push_str(&match &kept {
        Ok(()) => format!("Evidence was saved as {FILE}.\n\n"),
        Err(_) => "Evidence could not be saved. This result cannot be replayed.\n\n".into(),
    });
    screen.push_str(&report(&exchange.live, &saved, &trusted, kept.is_ok()));
    fs::write(out, displayed(&screen))?;

    let disposed = std::mem::replace(&mut exchange.disposed, Ok(()));
    // Without a saved file this only drops the runner.
    let reopened = kept.map(|()| Reopened::at(&file, host, exchange));
    // The runner is gone and has tried once more to remove what it held.
    let released = if blocked { Ok(()) } else { root.close() };

    if released.is_err() {
        fs::write(out, displayed(&(left + &screen)))?;
    }

    let reopened = reopened?;

    match disposed.and(released) {
        Ok(()) => Ok(reopened),
        Err(e) => Err(Failed::Disposal(isolated::describe(&e))),
    }
}

/// Read the file back, because only one that still has the exchange's digest
/// can be replayed.
fn save(file: &Path, bytes: &[u8], trusted: &str) -> io::Result<()> {
    fs::write(file, bytes)?;

    if digest(&fs::read(file)?) != trusted {
        return Err(io::Error::other("the saved exchange cannot be read back"));
    }

    Ok(())
}

fn heading(replay: &Replay, mode: Mode) -> &'static str {
    let accounts = || attempts(replay).filter_map(Activity::runner);
    let mut launches = accounts().flat_map(|account| &account.launches);

    if launches.any(|launch| launch.reached == Some(true)) {
        match mode {
            Mode::Isolated => "Executed on this host inside the isolation boundary.",
            _ => "Executed on this host without isolation.",
        }
    } else if accounts().any(|account| account.boundary.is_some()) {
        "Launched on this host. Nobody can tell what was reached."
    } else {
        "Unavailable on this host. The reviewed program was neither built nor run."
    }
}

/// Name the first unfinished attempt and say what kept it from a clean end.
pub(super) fn verified(replay: &Replay) -> Result<(), Failed> {
    let unfinished = attempts(replay).find_map(|activity| match activity {
        Activity::Recorded(record, _) if !record.clean() => {
            let attempt = diagnostic(&record.attempt, 128);
            Some(format!("{attempt} · {}", activity.reason()))
        }
        _ => None,
    });

    match finding(replay).outcome() {
        Outcome::Passed => Ok(()),
        Outcome::Failed => Err(Failed::NotMet),
        Outcome::Incomplete => Err(Failed::Unverified(unfinished.unwrap_or_default())),
    }
}

pub(super) fn attempts(replay: &Replay) -> impl Iterator<Item = &Activity> {
    replay.observations[&finding(replay).program].attempts()
}

/// The digest of every record and of the exchange, then what a researcher
/// reads. `kept` tells whether there is a file to replay.
pub(super) fn report(replay: &Replay, saved: &Value, trusted: &str, kept: bool) -> String {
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

    out.push_str(&format!("exchange · SHA-256 {trusted}\n\n"));

    let reproduce = if kept {
        format!("examples/isolated-runner/exchange.sh replay FILE {trusted}")
    } else {
        "not possible, because the evidence could not be saved".into()
    };

    out + &render("exchange", replay, &reproduce)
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
        // The group of the first launch was lost before it was identified.
        assert_eq!(screen.contains("Nobody can tell what was reached"), stuck);
        assert_eq!(screen.contains("Executed"), !stuck);

        if stuck {
            fs::remove_dir_all(parent).unwrap();
        }
    }
}

/// The digest as a researcher would copy it, on a row of its own.
fn shown_digest(screen: &str) -> &str {
    let mut rows = screen.lines();
    let digest = rows.find_map(|row| row.strip_prefix("exchange · SHA-256 "));
    digest.unwrap_or_else(|| panic!("{screen}"))
}

#[test]
fn a_saved_exchange_replays_from_a_copy_of_its_own_file() {
    let (host, root) = Host::simulated(&assignment::correct());
    let to = tempfile::tempdir().unwrap();
    let out = to.path().join("screen");
    drop(conduct(host, root, "double", to.path(), &out).unwrap());
    let screen = fs::read_to_string(out).unwrap();
    assert!(screen.contains("Evidence was saved as exchange.json."));
    assert!(!screen.contains("could not be saved"));

    // All that is left is what the exchange wrote and what the screen said.
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy");
    fs::copy(to.path().join(FILE), &copy).unwrap();
    drop(to);
    let trusted = shown_digest(&screen);
    let command = format!("examples/isolated-runner/exchange.sh replay FILE {trusted}\n");
    assert!(screen.contains(&format!("Reproduce       {command}")));
    let again = reopen(&fs::read(copy).unwrap(), trusted).unwrap();
    let report = again.split_once("\n\n").unwrap().1;
    assert!(report.contains("PASSED THE LISTED CONTROLS · 2/2"));
    assert!(screen.ends_with(report), "{screen}\n{again}");
}

/// Whoever has to clean up learns where, also if there is no saved file.
#[test]
fn a_failed_disposal_hides_neither_the_decision_nor_its_digest() {
    for saved in [true, false] {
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
        let dir = to.path().join(if saved { "" } else { "gone" });
        let error = conduct(host, root, "double", &dir, &out).err().unwrap();
        assert_eq!(matches!(error, Failed::Disposal(_)), saved, "{error}");
        assert_eq!(matches!(error, Failed::Io(_)), !saved, "{error}");
        let shown = error.to_string();
        assert!(!shown.contains(parent.to_str().unwrap()), "{shown}");

        let screen = fs::read_to_string(out).unwrap();
        assert!(screen.starts_with(&format!("Left in place   {}\n", parent.display())));
        assert!(screen.contains("PASSED THE LISTED CONTROLS · 2/2"));
        assert_eq!(
            screen.contains("Evidence was saved as exchange.json."),
            saved
        );
        assert_eq!(screen.contains("exchange.sh replay FILE"), saved);

        if saved {
            let trusted = digest(&fs::read(dir.join(FILE)).unwrap());
            assert_eq!(shown_digest(&screen), trusted);
        }

        set_mode(&sealed().unwrap(), 0o700);
        fs::remove_dir_all(parent).unwrap();
    }
}

#[test]
fn an_exchange_that_cannot_be_saved_is_shown_without_a_way_to_replay_it() {
    let to = tempfile::tempdir().unwrap();
    // It accepts every byte and keeps none.
    let sink = to.path().join("sink");
    fs::create_dir(&sink).unwrap();
    symlink("/dev/null", sink.join(FILE)).unwrap();

    for dir in [to.path().join("gone"), sink] {
        let (host, root) = Host::simulated(&assignment::correct());
        let parent = root.path().to_owned();
        let out = to.path().join("screen");
        let error = conduct(host, root, "double", &dir, &out).err().unwrap();
        assert!(matches!(error, Failed::Io(_)), "{error}");
        let screen = fs::read_to_string(out).unwrap();

        for said in [
            "Evidence could not be saved. This result cannot be replayed.",
            "PASSED THE LISTED CONTROLS · 2/2",
            "Reproduce       not possible, because the evidence could not be saved",
        ] {
            assert!(screen.contains(said), "{said}\n{screen}");
        }

        assert!(valid_hash(shown_digest(&screen)));

        for claim in ["exchange.sh", FILE, "was saved"] {
            assert!(!screen.contains(claim), "{claim}\n{screen}");
        }

        assert!(!parent.exists());
    }
}

#[test]
fn an_unfinished_exchange_names_the_attempt_that_stopped_it() {
    let (mut host, _root) = Host::simulated(&assignment::acting("answer; exit 3"));
    let live = host.submit(&CONTROLS, "x").unwrap().live;
    let error = verified(&live).unwrap_err().to_string();
    assert!(
        error.contains("unverified on this host. x-trial-1 · exit 3"),
        "{error}"
    );

    let (mut host, _root) = Host::simulated(&assignment::zero_is_positive());
    let live = host.submit(&CONTROLS, "x").unwrap().live;
    assert!(matches!(verified(&live), Err(Failed::NotMet)));
}
