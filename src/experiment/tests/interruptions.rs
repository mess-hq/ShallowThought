//! Re-enter this test executable with a fresh address space and an independent
//! append-only invocation log. Checkpoint handshakes exist only in lib tests.

mod daemon;
pub(in crate::experiment) use daemon::double;

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use rustix::event::{PollFd, PollFlags, poll};

use super::*;
use crate::experiment::store::Store;

const ALL: [&str; 5] = [
    "version",
    "baseline",
    "candidate",
    "baseline-time",
    "candidate-time",
];

pub(in crate::experiment) fn checkpoint(point: &str) {
    if point == "rename"
        && let Some(dir) = std::env::var_os("THO_TEST_WORKER_DIR")
    {
        let mut log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(Path::new(&dir).join("publications"))
            .unwrap();
        writeln!(log, "published").unwrap();
    }

    if !std::env::var("THO_TEST_POINT").is_ok_and(|points| points.split(',').any(|p| p == point)) {
        return;
    }

    // The worker may already be waiting on stdin. Give the first
    // pre-intent reader its own release in this fixture only.
    if matches!(point, "read-committed" | "pre-intent") {
        let root = std::env::var_os("THO_TEST_WORKER_DIR").unwrap();
        let path = Path::new(&root).join("reader.sock");

        if path.exists() {
            return;
        }

        let gate = UnixDatagram::bind(path).unwrap();
        gate.set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        eprintln!("ready {point}");
        assert_eq!(gate.recv(&mut [0]).unwrap(), 1);
        return;
    }

    eprintln!("ready {point}");
    std::io::stdin().read_exact(&mut [0]).unwrap();
}

fn command(root: &Path, mode: &str) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "experiment::tests::interruptions::worker",
        "--nocapture",
    ])
    .current_dir(root)
    .env_clear()
    .env("THO_TEST_MODE", mode);
    cmd
}

fn pause(cmd: &mut Command, point: &str) -> Child {
    pause_with_stdout(cmd, point, Stdio::null())
}

fn pause_with_stdout(cmd: &mut Command, point: &str, stdout: Stdio) -> Child {
    let mut child = cmd
        .env("THO_TEST_POINT", point)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(stdout)
        .spawn()
        .unwrap();
    announced(&mut child, point);
    child
}

// A blocked run never reaches its checkpoint, and an idle service keeps the
// pipe open. Without a limit one lost checkpoint would hang the whole suite.
fn announced(child: &mut Child, point: &str) {
    assert!(
        announcement(child, point) == format!("ready {point}\n"),
        "unexpected response at checkpoint {point}"
    );
}

fn announcement(child: &mut Child, point: &str) -> String {
    let until = Instant::now() + Duration::from_secs(60);
    let pipe = child.stderr.as_mut().unwrap();
    let mut line = Vec::new();

    while line.last() != Some(&b'\n') {
        let left = until.saturating_duration_since(Instant::now());
        let ready = poll(
            &mut [PollFd::new(&*pipe, PollFlags::IN)],
            Some(&left.try_into().unwrap()),
        )
        .unwrap();
        assert!(ready > 0, "no checkpoint {point} in 60 s");
        let mut byte = [0];
        assert!(
            pipe.read(&mut byte).unwrap() > 0,
            "exited before checkpoint {point}"
        );
        line.push(byte[0]);
    }

    String::from_utf8(line).map_err(|e| e.utf8_error()).unwrap()
}

fn kill(mut child: Child) {
    crash(&mut child);
}

/// Leave actual uncommitted pages on disk, with their rollback journal.
pub(in crate::experiment) fn interrupt_draft_write(home: &Path) -> [Vec<u8>; 2] {
    let database = home.join("drafts.sqlite3");
    let before = fs::read(&database).unwrap();
    kill(pause(
        &mut command(home, "draft-transaction"),
        "transaction",
    ));
    let after = fs::read(database).unwrap();
    let journal = fs::read(home.join("drafts.sqlite3-journal")).unwrap();
    assert!(before != after && journal.len() > 512);
    [after, journal]
}

/// Kills a child without letting the checkpoint that holds it continue.
///
/// `wait` closes the child's input before it waits. On a busy Mac the held
/// checkpoint can read that end of input before the signal takes effect, and
/// panic. If it holds the serving thread, the daemon then unwinds and removes
/// its socket like one that was asked to stop, and a waiting client rightly
/// starts a replacement. Keep the input open until the child is gone.
fn crash(child: &mut Child) {
    let input = child.stdin.take();
    child.kill().unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(9));
    drop(input);
}

fn finish(cmd: &mut Command, expected: &str) {
    let output = cmd.output().unwrap();
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.success(), expected.is_empty(), "{diagnostic}");
    assert!(diagnostic.contains(expected), "{diagnostic}");
}

fn log(step: Step) {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open("calls")
        .unwrap();
    writeln!(log, "{}", step.name()).unwrap();
}

#[test]
fn worker() {
    let Ok(mode) = std::env::var("THO_TEST_MODE") else {
        return;
    };

    match mode.as_str() {
        "live" => {
            let held = File::create_new(".result.tho/held").unwrap();
            held.lock().unwrap();
            log(Step::Version);
            checkpoint("live");
            return;
        }
        "inspect" => {
            let snapshot: Value =
                serde_json::from_str(&status(Path::new("result"), "inspection", true).unwrap())
                    .unwrap();
            assert_eq!(snapshot["completed"].as_array().unwrap().len(), 3);
            return;
        }
        "transaction" | "index-transaction" | "draft-transaction" => {
            let (name, sql) = match mode.as_str() {
                "transaction" => (
                    ".result.tho/run.sqlite3",
                    "BEGIN; UPDATE run SET journal=x'00'",
                ),
                "index-transaction" => (".tho/runs.sqlite3", "BEGIN; DELETE FROM runs"),
                _ => (
                    "drafts.sqlite3",
                    "BEGIN; UPDATE session SET greeting='interrupted'",
                ),
            };
            let db = Connection::open(name).unwrap();
            db.execute_batch(sql).unwrap();
            db.cache_flush().unwrap();
            checkpoint("transaction");
            panic!("owner should have died");
        }
        "supervisor" => return supervise_orphan(),
        "planning" => return crate::experiment::session::fixture::drive(),
        "desktop" => return daemon::desktop::client(),
        "cli" => return cli_worker(),
        _ => {}
    }

    let start = (mode == "run").then_some(Path::new("source/proposal.json"));
    let result = recovery::drive(
        start,
        Path::new("result"),
        "test",
        &AtomicBool::new(mode == "cancel"),
        || Ok("fixture".into()),
        |inputs, step, _, _| {
            assert_eq!(inputs.candidate, b"optimized");

            if mode == "orphan" {
                command(Path::new("."), "live")
                    .env("THO_TEST_POINT", "live")
                    .status()
                    .unwrap();
                panic!("owner should have died");
            }

            log(step);

            if step == Step::Candidate && Path::new("fail").exists() {
                return Capture {
                    status: Status::Exit(7),
                    stdout: vec![0xff],
                    stderr: b"diagnostic".to_vec(),
                };
            }

            if Path::new("reject").exists() {
                rejecting(inputs, step)
            } else {
                passing(inputs, step)
            }
        },
    );
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

impl Fixture {
    fn cmd(&self, mode: &str) -> Command {
        command(self.root.path(), mode)
    }

    fn crash(&self, point: &str) {
        kill(pause(&mut self.cmd("run"), point));
        fs::remove_dir_all(self.root.path().join("source")).unwrap();
    }

    fn calls(&self, expected: &[&str]) {
        let text = fs::read_to_string(self.root.path().join("calls")).unwrap_or_default();
        assert_eq!(text.lines().collect::<Vec<_>>(), expected);
    }

    fn database(&self) -> PathBuf {
        self.root.path().join(".result.tho/run.sqlite3")
    }

    #[track_caller]
    fn assert_database_unchanged(&self, before: &[u8], phase: &str) {
        assert!(
            fs::read(self.database()).unwrap() == before,
            "run database changed during {phase}"
        );
    }

    // Commit edited text with a valid checksum, as a buggy owner or a later
    // code path that skipped the control checks could have saved it.
    fn rewrite_journal(&self, edit: impl FnOnce(&str) -> String) {
        let db = Connection::open(self.database()).unwrap();
        let bytes: Vec<u8> = db
            .query_row("SELECT journal FROM run WHERE id=1", [], |r| r.get(0))
            .unwrap();
        let journal = edit(std::str::from_utf8(&bytes).unwrap()).into_bytes();
        let checksum = bundle::digest(&journal);
        db.execute(
            "UPDATE run SET journal=?, sha256=? WHERE id=1",
            (journal, checksum),
        )
        .unwrap();
    }

    fn snapshot(&self) -> Value {
        let before = fs::read(self.database()).unwrap();
        let text = status(&self.out, "inspection", true).unwrap();
        self.assert_database_unchanged(&before, "path inspection");
        serde_json::from_str(&text).unwrap()
    }

    fn expire(&self) {
        let mut store = Store::open(&self.out, false).unwrap();
        let journal = &mut store.journal;

        // Simulate downtime by moving the entire v6 timeline into the past.
        if let Some(start) = journal.started_ms {
            let shift = journal.deadline_ms - start;
            journal.started_ms = Some(start - shift);
            journal.deadline_ms -= shift;

            for intent in journal
                .completed
                .iter_mut()
                .map(|c| &mut c.intent)
                .chain(&mut journal.pending)
            {
                intent.started_ms -= shift;
            }
        } else {
            journal.deadline_ms = 1;
        }

        store.save().unwrap();
    }
}

#[test]
fn kill_at_each_safe_boundary_and_resume_from_frozen_bytes() {
    for (point, count, reject) in [
        ("freeze", 0, false),
        ("candidate", 3, false),
        ("candidate", 3, true),
        ("baseline-time", 4, false),
        ("candidate-time", 5, false),
        ("prepared", 5, false),
        ("rename", 5, false),
    ] {
        let f = Fixture::new();

        if reject {
            File::create(f.root.path().join("reject")).unwrap();
        }

        f.crash(point);
        f.calls(&ALL[..count]);
        let before = f.snapshot();
        assert_eq!(before["completed"].as_array().unwrap().len(), count);
        assert_eq!(f.out.exists(), point == "rename");

        if point == "rename" {
            assert_eq!(before["publication"], "unacknowledged");
        }

        if reject {
            assert_eq!(before["result"], "rejected");
        }

        finish(&mut f.cmd("resume"), "");
        let expected = if reject { &ALL[..3] } else { &ALL[..] };
        f.calls(expected);
        let after = f.snapshot();
        assert_eq!(after["run_id"], before["run_id"]);
        assert_eq!(after["deadline_unix_ms"], before["deadline_unix_ms"]);
        assert_eq!(
            &after["completed"].as_array().unwrap()[..count],
            before["completed"].as_array().unwrap()
        );
        assert_eq!(after["publication"], "published");
        let bytes = fs::read(f.database()).unwrap();
        finish(&mut f.cmd("resume"), "");
        assert_eq!(fs::read(f.database()).unwrap(), bytes);
        f.calls(expected);
        replay_with(&f.out, if reject { rejecting } else { passing }).unwrap();
    }
}

#[test]
fn failed_capture_remains_unresolved_without_retry() {
    let f = Fixture::new();
    File::create(f.root.path().join("fail")).unwrap();
    f.crash("candidate");
    assert_eq!(f.snapshot()["result"], "unresolved");
    finish(&mut f.cmd("resume"), "diagnostic");
    finish(&mut f.cmd("resume"), "candidate failed (exit 7)");
    assert_eq!(fs::read(f.out.join("candidate.stdout")).unwrap(), [0xff]);
    assert_eq!(f.file("candidate.stderr"), "diagnostic");
    assert!(refuse_before_execution(&f.out).contains("diagnostic"));
    f.calls(&ALL[..3]);
}

#[test]
fn status_reads_a_hot_journal_without_repairing_it() {
    let f = Fixture::new();
    f.crash("candidate");
    let before = f.snapshot();
    kill(pause(&mut f.cmd("transaction"), "transaction"));
    let rollback = f.database().with_file_name("run.sqlite3-journal");
    let db = fs::read(f.database()).unwrap();
    let bytes = fs::read(&rollback).unwrap();
    assert_eq!(f.snapshot(), before);

    // Each reader recovers its own copy, but both inspect the same source.
    let first = Store::open(&f.out, true).unwrap();
    first.reopen_for_inspection().unwrap();
    drop(first);

    // macOS uses a symlinked temporary parent by default.
    let tmp = f.root.path().join("tmp");
    std::os::unix::fs::symlink(f.root.path(), &tmp).unwrap();
    finish(f.cmd("inspect").env("TMPDIR", tmp), "");
    f.assert_database_unchanged(&db, "hot journal inspection");
    assert!(fs::read(rollback).unwrap() == bytes, "hot journal changed");
    finish(&mut f.cmd("resume"), "");
    f.calls(&ALL);
}

#[test]
fn concurrent_inspections_of_idle_run() {
    concurrent_inspections(false);
}

#[test]
fn concurrent_inspections_of_hot_journal() {
    concurrent_inspections(true);
}

fn concurrent_inspections(hot: bool) {
    let f = Fixture::new();
    f.crash("candidate");
    let committed = f.snapshot();
    assert_eq!(committed["owner_active"], false);

    if hot {
        kill(pause(&mut f.cmd("transaction"), "transaction"));
    }

    let rollback = f.database().with_file_name("run.sqlite3-journal");
    let db = fs::read(f.database()).unwrap();
    let journal = hot.then(|| fs::read(&rollback).unwrap());
    let inspect = || {
        pause_with_stdout(
            f.cmd("cli")
                .env("THO_TEST_ARGS", "tho status result --json"),
            "snapshot",
            Stdio::piped(),
        )
    };
    // Both processes have probed the lock, but neither has opened SQLite.
    let first = inspect();
    let second = inspect();

    for mut reader in [second, first] {
        finish(
            f.cmd("cli")
                .env("THO_TEST_ARGS", "tho resume --trust-local result"),
            "Resume after inspection finishes",
        );
        reader.stdin.take().unwrap().write_all(b"x").unwrap();
        assert_eq!(status_json(reader.wait_with_output().unwrap()), committed);
        assert_eq!(fs::read(f.database()).unwrap(), db);
        assert_eq!(rollback.try_exists().unwrap(), hot);
        if let Some(bytes) = &journal {
            assert_eq!(&fs::read(&rollback).unwrap(), bytes);
        }
    }

    f.calls(&ALL[..3]);
    finish(&mut f.cmd("resume"), "");
    f.calls(&ALL);
}

#[test]
fn uncertain_intent_blocks_even_after_deadline_and_owner_exit() {
    let f = Fixture::new();
    f.crash("intent");
    f.expire();
    let snapshot = f.snapshot();
    assert_eq!(snapshot["outstanding"]["step"], "version");
    assert_eq!(snapshot["owner_active"], false);
    finish(&mut f.cmd("resume"), "completion unknown");
    assert_eq!(snapshot, f.snapshot());
    f.calls(&[]);
}

#[test]
fn owner_death_with_a_live_child() {
    // Isolate Linux adoption from unrelated tests in the parallel test runner.
    let root = tempdir().unwrap();
    finish(&mut command(root.path(), "supervisor"), "");
}

fn supervise_orphan() {
    #[cfg(target_os = "linux")]
    rustix::process::set_child_subreaper(Some(rustix::process::getpid())).unwrap();
    let f = Fixture::new();
    f.crash("freeze");
    let mut owner = pause(&mut f.cmd("orphan"), "live");
    let mut release = owner.stdin.take().unwrap();
    let mut eof = owner.stderr.take().unwrap();
    kill(owner);
    let held = File::open(f.root.path().join(".result.tho/held")).unwrap();
    assert!(held.try_lock().is_err());
    let snapshot = f.snapshot();
    assert_eq!(snapshot["outstanding"]["step"], "version");
    finish(&mut f.cmd("resume"), "completion unknown");
    assert!(held.try_lock().is_err());
    assert!(f.root.path().join(".result.tho/held").exists());
    release.write_all(b"x").unwrap();
    eof.read_to_end(&mut vec![]).unwrap();
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{WaitOptions, waitpid};
        let (_, exit) = waitpid(None, WaitOptions::empty()).unwrap().unwrap();
        assert_eq!(exit.exit_status(), Some(0));
    }
    held.try_lock().unwrap();
    finish(&mut f.cmd("resume"), "completion unknown");
    f.calls(&ALL[..1]);
}

#[test]
fn racing_resumes_and_duplicate_completions() {
    let f = Fixture::new();
    f.crash("candidate");
    let mut first = pause(&mut f.cmd("resume"), "baseline-time");
    assert_eq!(f.snapshot()["owner_active"], true);
    finish(&mut f.cmd("resume"), "another owner");
    first.stdin.take().unwrap().write_all(b"x").unwrap();
    assert!(first.wait().unwrap().success());
    f.calls(&ALL);

    let f = Fixture::new();
    f.crash("freeze");
    let mut store = Store::open(&f.out, false).unwrap();
    let id = store.begin(Step::Version).unwrap();
    store
        .complete(&id, Duration::from_millis(17), success("v1"))
        .unwrap();
    assert!(
        store
            .complete(&id, Duration::ZERO, success("late"))
            .is_err()
    );
    let next = store.begin(Step::Baseline).unwrap();
    assert!(
        store
            .complete(&id, Duration::ZERO, success("late"))
            .is_err()
    );
    drop(store);
    let store = Store::open(&f.out, true).unwrap();
    assert_eq!(store.journal.pending.unwrap().id, next);
    assert_eq!(store.journal.completed.len(), 1);
    assert_eq!(store.journal.completed[0].elapsed_ms, 17);
    assert_eq!(store.journal.completed[0].capture.stdout, b"v1");
}

#[test]
fn recorded_cancellation_and_expiry_close_only_admission() {
    for point in ["cancel", "expire", "candidate-time", "reject"] {
        let f = Fixture::new();

        if point == "reject" {
            File::create(f.root.path().join("reject")).unwrap();
        }

        let done = point == "candidate-time";
        f.crash(if done { point } else { "candidate" });

        if point == "cancel" {
            kill(pause(&mut f.cmd("cancel"), "closed"));
            assert_eq!(f.snapshot()["closed"], "cancelled");
        } else {
            f.expire();
        }

        let established = done || point == "reject";
        finish(
            &mut f.cmd("resume"),
            if established { "" } else { "UNRESOLVED" },
        );
        f.calls(if done { &ALL } else { &ALL[..3] });
        assert_eq!(
            f.record()["verdict"],
            if done {
                "passed"
            } else if established {
                "rejected"
            } else {
                "unresolved"
            }
        );
        if !established {
            assert!(refuse_before_execution(&f.out).contains("UNRESOLVED"));
        }
    }
}

#[test]
fn damaged_state_or_failed_commit_never_admits_another_step() {
    for (fault, expected, count) in [
        (
            "DELETE FROM inputs WHERE name='candidate'",
            "frozen candidate",
            3,
        ),
        (
            "UPDATE inputs SET data=x'00' WHERE name='baseline'",
            "checksum mismatch",
            3,
        ),
        ("UPDATE run SET journal=x'00'", "checksum mismatch", 3),
        (
            "INSERT INTO inputs VALUES('extra', x'00')",
            "unexpected input in frozen run",
            3,
        ),
        // A legacy journal cannot claim the named schema.
        (
            "PRAGMA user_version=2",
            "unsupported recovery schema 2 for this frozen definition",
            3,
        ),
        ("PRAGMA user_version=3", "unsupported recovery schema 3", 3),
        (
            "CREATE TRIGGER fail BEFORE UPDATE ON run BEGIN SELECT RAISE(ABORT, 'write failed'); END",
            "write failed",
            3,
        ),
        (
            "CREATE TRIGGER fail BEFORE UPDATE ON run WHEN json_extract(CAST(OLD.journal AS TEXT), '$.pending') IS NOT NULL BEGIN SELECT RAISE(ABORT, 'write failed'); END",
            "write failed",
            4,
        ),
    ] {
        let f = Fixture::new();
        f.crash("candidate");
        Connection::open(f.database())
            .unwrap()
            .execute_batch(fault)
            .unwrap();
        finish(&mut f.cmd("resume"), expected);

        if count == 4 {
            finish(&mut f.cmd("resume"), "completion unknown");
            assert_eq!(f.snapshot()["completed"].as_array().unwrap().len(), 3);
        }

        assert!(!f.out.exists());
        f.calls(&ALL[..count]);
    }
}

#[test]
fn changed_context_and_inconsistent_order_block_before_dispatch() {
    let f = Fixture::new();
    f.crash("candidate");

    for (build, identity) in [("other", "fixture"), ("test", "other")] {
        let error = recovery::drive(
            None,
            &f.out,
            build,
            &AtomicBool::new(false),
            || Ok(identity.into()),
            |_, _, _, _| panic!("changed context"),
        )
        .unwrap_err();
        assert!(error.to_string().contains("incompatible"), "{error}");
    }

    let mut store = Store::open(&f.out, false).unwrap();
    store.journal.completed.swap(1, 2);
    store.save().unwrap();
    drop(store);
    finish(&mut f.cmd("resume"), "inconsistent recovery prefix");
    f.calls(&ALL[..3]);
}

#[test]
fn conflicts_and_failed_acknowledgement_preserve_exact_evidence() {
    for point in ["prepared", "rename"] {
        let f = Fixture::new();
        f.crash(point);

        if point == "prepared" {
            fs::create_dir(&f.out).unwrap();
        }

        fs::write(f.out.join("other"), "competitor").unwrap();
        finish(&mut f.cmd("resume"), "conflicting destination");
        assert_eq!(f.file("other"), "competitor");
        assert_eq!(f.snapshot()["publication"], "conflict");
        fs::remove_file(f.out.join("other")).unwrap();

        if point == "prepared" {
            fs::remove_dir(&f.out).unwrap();
        } else {
            let original = f.file("candidate.stdout");
            fs::write(f.out.join("candidate.stdout"), "damaged").unwrap();
            finish(&mut f.cmd("resume"), "conflicting destination");
            fs::write(f.out.join("candidate.stdout"), original).unwrap();
        }

        finish(&mut f.cmd("resume"), "");
        fs::rename(&f.out, f.root.path().join("away")).unwrap();
        finish(&mut f.cmd("resume"), "published destination missing");
        assert!(!f.out.exists());
        f.calls(&ALL);
    }
}

fn status_json(output: std::process::Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(stdout.lines().find(|s| s.starts_with('{')).unwrap()).unwrap()
}

fn cli_worker() {
    use crate::cli::{Version, run_with_cancel};
    let version = Version {
        version: env!("CARGO_PKG_VERSION").into(),
        commit: env!("THO_BUILD_COMMIT").into(),
        date: env!("THO_BUILD_DATE").into(),
        rustc: env!("THO_BUILD_RUSTC").into(),
    };
    let args = std::env::var("THO_TEST_ARGS").unwrap();
    let code = run_with_cancel(
        args.split_whitespace(),
        &version,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &AtomicBool::new(false),
    );
    std::process::exit(code);
}

#[test]
#[ignore = "explicit Go qualification after a release build"]
fn recover_go() {
    let replay = Path::new("target/release/tho").canonicalize().unwrap();
    for name in ["ordered", "sorted"] {
        let root = tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let src = dir.join("fixture");
        fs::create_dir(&src).unwrap();

        for entry in fs::read_dir("examples/dedup").unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), src.join(entry.file_name())).unwrap();
        }

        // A regular owner cannot execute a 0645 file, even though others can.
        let shadow = dir.join("shadow");
        fs::create_dir(&shadow).unwrap();

        for name in ["go", "mv"] {
            let file = shadow.join(name);
            fs::write(&file, "#!/bin/sh\nexit 99\n").unwrap();
            let mode = if rustix::process::geteuid().is_root() {
                0o644
            } else {
                0o645
            };
            fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
        }

        // Both wrappers drop the shadow and wrapper directories before dispatch.
        let mv = dir.join("mv");
        fs::write(
            &mv,
            r#"#!/bin/sh
set -eu
echo mv >> "${0%/*}/moves"
PATH=${PATH#*:*:}
export PATH
exec mv "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&mv, fs::Permissions::from_mode(0o700)).unwrap();
        let shim = dir.join("go");
        fs::write(
            &shim,
            r#"#!/bin/sh
set -eu
step=version
if [ "$1" = run ]; then
    step=candidate
    while read -r line; do
        if [ "$line" = next: ]; then step=baseline; fi
    done < implementation.go
    if [ "$5" = time ]; then step=$step-time; fi
fi
echo "$step" >> "${0%/*}/calls"
PATH=${PATH#*:*:}
export PATH
exec go "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o700)).unwrap();
        let path = format!(
            "{}:{}:{}",
            shadow.display(),
            dir.display(),
            std::env::var("PATH").unwrap()
        );
        let cli = |args: &str| {
            let mut cmd = command(&dir, "cli");
            cmd.env("THO_TEST_ARGS", args).env("PATH", &path);
            cmd
        };
        let calls = || {
            fs::read_to_string(dir.join("calls"))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let inspect = || {
            let snapshot = status_json(cli("tho status result --json").output().unwrap());
            println!("{name} {snapshot}");
            snapshot
        };
        let run = format!("tho run fixture/{name}.json --out result");

        for invalid in [format!("relative:{path}"), format!("{path}:")] {
            finish(
                cli(&run).env("PATH", invalid),
                "PATH must contain only absolute",
            );
            assert!(!dir.join("calls").exists());
            assert!(!dir.join("moves").exists());
        }

        kill(pause(&mut cli(&run), "candidate"));
        fs::remove_dir_all(src).unwrap();
        let before = inspect();
        assert_eq!(before["completed"].as_array().unwrap().len(), 3);
        assert_eq!(calls(), ALL[..3]);
        let moves = || {
            fs::read_to_string(dir.join("moves"))
                .unwrap()
                .lines()
                .count()
        };
        assert_eq!(moves(), 4);

        if name == "ordered" {
            let db = dir.join(".result.tho/run.sqlite3");
            let committed = fs::read(&db).unwrap();
            for tool in [&shim, &mv] {
                let original = fs::read(tool).unwrap();
                fs::write(
                    tool,
                    b"#!/bin/sh\necho changed >> \"${0%/*}/calls\"\nexit 99\n",
                )
                .unwrap();
                let blocked = inspect();
                assert!(
                    blocked["next_action"]
                        .as_str()
                        .unwrap()
                        .contains("incompatible")
                );
                assert_eq!(blocked["completed"], before["completed"]);
                assert!(blocked["outstanding"].is_null());
                finish(&mut cli("tho resume --trust-local result"), "incompatible");
                assert_eq!(fs::read(&db).unwrap(), committed);
                assert_eq!(calls(), ALL[..3]);
                assert_eq!(moves(), 4);
                fs::write(tool, original).unwrap();
                assert_eq!(inspect(), before);
            }
        } else {
            // Publication of a terminal result must not need a usable PATH.
            finish(cli("tho resume --trust-local result").env("PATH", ""), "");
        }

        finish(&mut cli("tho resume --trust-local result"), "");
        finish(&mut cli("tho resume --trust-local result"), "");
        let after = inspect();
        assert_eq!(after["run_id"], before["run_id"]);
        assert_eq!(
            &after["completed"].as_array().unwrap()[..3],
            before["completed"].as_array().unwrap()
        );
        assert_eq!(after["publication"], "published");
        let expected = if name == "ordered" {
            &ALL[..]
        } else {
            &ALL[..3]
        };
        assert_eq!(calls(), expected);
        assert_eq!(moves(), if name == "ordered" { 8 } else { 4 });
        println!(
            "{name} before replay: 3 + {} {expected:?}",
            expected.len() - 3
        );

        let portable = tempdir().unwrap();
        fs::copy(&replay, portable.path().join("tho")).unwrap();
        let bundle = portable.path().join(name);
        fs::create_dir(&bundle).unwrap();

        for file in fs::read_dir(dir.join("result")).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), bundle.join(file.file_name())).unwrap();
        }

        root.close().unwrap();
        let output = Command::new(portable.path().join("tho"))
            .current_dir(portable.path())
            .args(["replay", "--trust-local", name])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let message = String::from_utf8(output.stdout).unwrap();
        assert!(message.contains("REPLAY AGREES"));
        assert!(message.contains(if name == "ordered" {
            "PASSED"
        } else {
            "REJECTED"
        }));
        println!("{message}");
    }
}
