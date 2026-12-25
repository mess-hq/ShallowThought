//! The owner, each cold reader and the outer cleanup guard live in separate
//! processes. Only the guard has the child's handle and owns the outer tree.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process_group};

use super::*;

const ROLE: &str = "THO_TEST_RECOVERY";
const WORKER: &str = "experiment::process::isolated::tests::exchange::recovery::process::worker";
const LIMIT: Duration = Duration::from_secs(60);

struct Guard {
    child: Child,
    pipe: BufReader<UnixStream>,
}

impl Guard {
    fn spawn(dir: &Path, role: &str) -> Self {
        let (test, worker) = UnixStream::pair().unwrap();

        for end in [&test, &worker] {
            end.set_read_timeout(Some(LIMIT)).unwrap();
            end.set_write_timeout(Some(LIMIT)).unwrap();
        }

        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", WORKER, "--nocapture", "--ignored"])
            .env_clear()
            .env(ROLE, role)
            .current_dir(dir)
            .stdin(Stdio::from(OwnedFd::from(worker.try_clone().unwrap())))
            .stderr(Stdio::from(OwnedFd::from(worker)))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            child,
            pipe: BufReader::new(test),
        }
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        assert!(self.pipe.read_line(&mut line).unwrap() > 0);
        line
    }

    fn disconnect_observer(&mut self, dir: &Path) {
        assert_eq!(self.line(), "build committed\n");
        // Ordinary inspection must stay out of a live owner's database.
        assert!(matches!(Snapshot::inspect(dir), Err(Error::Held)));
        // Only this observer has a barrier. Drop its connection before
        // letting the owner advance.
        let mut db =
            Connection::open_with_flags(dir.join(journal::NAME), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let snapshot = Snapshot::read(&db.transaction().unwrap()).unwrap();
        assert_eq!(snapshot.current().unwrap().records.len(), 1);
        assert!(matches!(Writer::open(dir), Err(Error::Held)));
        drop((snapshot, db));
        self.pipe.get_mut().write_all(b"+").unwrap();
    }

    fn finish(mut self) -> String {
        let mut out = String::new();
        self.pipe.read_to_string(&mut out).unwrap();
        assert!(self.child.wait().unwrap().success(), "{out}");
        out
    }

    fn crash(mut self) -> (i64, Vec<String>, Receipt) {
        // Keep the socket open until death, so EOF cannot race the signal.
        // Only the test guard receives this deliberately delayed delivery.
        let pending = self.line();
        let receipt = serde_json::from_str(&pending).unwrap_or_else(|_| panic!("{pending}"));
        self.child.kill().unwrap();
        assert_eq!(self.child.wait().unwrap().signal(), Some(libc::SIGKILL));
        receipt
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn pause() {
    let mut byte = [0];
    io::stdin().read_exact(&mut byte).unwrap();
    assert_eq!(byte, *b"+");
}

#[test]
#[ignore = "re-entered by the owner-loss tests in their private directory"]
fn worker() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let dir = Path::new(".");

    match role.as_str() {
        "owner" | "interrupt" | "writing" => own(dir, &role),
        "complete" | "interrupted" => reopen(dir, role == "interrupted"),
        _ => panic!("unknown test role"),
    }
}

fn own(dir: &Path, role: &str) {
    let interrupt = role != "owner";
    let (host, _root) = fixture(dir, &correct());
    let controls = if interrupt { &THREE[..] } else { &CONTROLS[..] };
    let evidence = assignment(&host, controls, "x");
    let mut digests = Vec::new();

    let live = execute(dir, host, evidence, |point| {
        match point {
            Point::Recorded("x-build") => {
                eprintln!("build committed");
                pause();
            }
            Point::Returned(owner, "x-trial-2", receipt) if interrupt => {
                // The finite double has been reaped. The owner has not
                // committed this record. No child is unwatched at the gate.
                let _pending = (role == "writing").then(|| interrupted_write(dir));
                eprintln!("{}", serde_json::to_string(&(owner, &digests, receipt))?);
                pause();
                panic!("the owner should have been killed");
            }
            Point::Returned(_, _, receipt) => digests.push(digest(receipt.raw.as_bytes())),
            _ => {}
        }

        Ok(())
    })
    .unwrap();

    passed(&live, &correct());
    eprintln!("{}", screen(&live));
}

// Force a dirty page out while the transaction is still open. The last
// committed slot now has to come from the rollback journal.
fn interrupted_write(dir: &Path) -> Connection {
    let db = Connection::open_with_flags(
        dir.join(journal::NAME),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .unwrap();
    db.execute_batch("BEGIN IMMEDIATE; UPDATE slot SET sha='unfinished'")
        .unwrap();
    db.cache_flush().unwrap();
    db
}

fn reopen(dir: &Path, interrupted: bool) {
    // Read first. There is no host, executable handle, connection or ledger
    // from the original exchange in this address space.
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(!saved.damaged);
    assert_eq!(saved.history.checks.len(), 1);
    let check = saved.current().unwrap();
    let starts_before = starts(dir);
    assert_eq!(check.groups.concat(), starts_before);
    assert_eq!(
        check.groups.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 1, 1]
    );
    assert_eq!(check.held(), interrupted);
    assert_eq!(check.records.len(), if interrupted { 2 } else { 3 });
    let first = Record::decode(check.records[1].raw.as_bytes()).unwrap();
    assert_eq!(first.stdout, FAILS);
    assert!(first.clean());
    assert_eq!(first.runner, "tho-isolated-2");
    assert_eq!(check.bundle.is_none(), interrupted);

    if interrupted {
        assert_eq!(check.unresolved(), Some("x-trial-2"));
        assert!(check.disposal.is_none() && check.cleanup.is_none());
        eprintln!("{}", saved.trace());
        assert!(matches!(run(dir, &THREE, "x"), Err(Error::Held)));
        assert!(matches!(run(dir, &THREE, "y"), Err(Error::Held)));
    } else {
        verify_bundle(check);
        assert!(matches!(run(dir, &CONTROLS, "x"), Err(Error::Spent)));
    }

    assert_eq!(starts(dir), starts_before);
    assert_eq!(Snapshot::inspect(dir).unwrap().tip, saved.tip);
}

fn verify_bundle(check: &history::Check) {
    let (raw, again) = check.bundle.as_ref().unwrap();
    passed(again, &correct());
    eprintln!("{}", screen(again));
    let bundle: Value = serde_json::from_str(raw).unwrap();

    for (id, receipt) in check.ids.iter().zip(&check.records) {
        let kept = &bundle["captures"][id]["recorded"];
        assert_eq!(kept["raw"], receipt.raw);
        assert_eq!(kept["sha256"], receipt.sha256);
        assert_eq!(
            kept["runner"]["diagnostics"],
            serde_json::to_value(&receipt.diagnostics).unwrap()
        );
    }
}

fn four_starts_and_no_survivors(dir: &Path) {
    let groups = starts(dir);
    assert_eq!(groups.len(), 4);

    // An independent observation by the fixture guard. Recovery never
    // signals a group, and these numbers never authorize cleanup.
    for group in groups {
        assert_eq!(
            test_kill_process_group(Pid::from_raw(group).unwrap()),
            Err(Errno::SRCH)
        );
    }
}

#[test]
fn an_observer_can_leave_and_replay_the_only_bundle_cold() {
    let root = new_slot();
    let dir = root.path();
    let mut owner = Guard::spawn(dir, "owner");
    owner.disconnect_observer(dir);
    let live = owner.finish();
    four_starts_and_no_survivors(dir);
    assert!(live.contains("PASSED THE LISTED CONTROLS · 2/2"));

    for _ in 0..2 {
        assert_eq!(Guard::spawn(dir, "complete").finish(), live);
    }

    four_starts_and_no_survivors(dir);
    println!("Simulated · passed 2/2 · 4 starts before reopen · 4 after both reopens");
}

#[test]
fn inspection_of_an_interrupted_write_leaves_both_files_intact() {
    let root = new_slot();
    let dir = root.path();
    let mut owner = Guard::spawn(dir, "writing");
    owner.disconnect_observer(dir);
    owner.crash();
    four_starts_and_no_survivors(dir);
    let database = dir.join(journal::NAME);
    let rollback = dir.join(format!("{}-journal", journal::NAME));
    let bytes = fs::read(&database).unwrap();
    let undo = fs::read(&rollback).unwrap();
    assert!(!undo.is_empty());
    assert!(
        bytes
            .windows(b"unfinished".len())
            .any(|s| s == b"unfinished")
    );
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(!saved.damaged);
    assert_eq!(saved.current().unwrap().unresolved(), Some("x-trial-2"));
    assert_eq!(Snapshot::inspect(dir).unwrap().tip, saved.tip);
    assert_eq!(fs::read(database).unwrap(), bytes);
    assert_eq!(fs::read(rollback).unwrap(), undo);

    // The next writer can recover the original but cannot repeat any work.
    assert_eq!(
        Guard::spawn(dir, "interrupted").finish(),
        format!("{}\n", saved.trace())
    );
    four_starts_and_no_survivors(dir);
}

#[test]
fn abrupt_owner_loss_preserves_the_prefix_and_blocks_both_assignments() {
    let root = new_slot();
    let dir = root.path();
    let mut owner = Guard::spawn(dir, "interrupt");
    owner.disconnect_observer(dir);
    let (old, digests, late) = owner.crash();
    four_starts_and_no_survivors(dir);

    // Take only the primary database at the crash barrier, before any
    // reopening can checkpoint a sidecar. It must still exclude dispatch.
    let primary = private_dir(dir).unwrap();

    for name in [journal::NAME, "starts"] {
        fs::copy(dir.join(name), primary.path().join(name)).unwrap();
    }

    let alone = Snapshot::inspect(primary.path()).unwrap();
    assert!(
        alone.current().is_some_and(history::Check::held),
        "lost claim"
    );
    let isolated = Guard::spawn(primary.path(), "interrupted").finish();
    four_starts_and_no_survivors(primary.path());
    let first = Guard::spawn(dir, "interrupted").finish();
    assert_eq!(first, isolated);
    assert_eq!(Guard::spawn(dir, "interrupted").finish(), first);
    assert_eq!(
        first,
        concat!(
            "x-build · completed · record verified\n",
            "x-trial-1 · completed · record verified\n",
            "x-trial-2 · launch recorded · no completion record\n",
            "x-trial-3 · never started\n",
            "Cleanup unconfirmed · new work blocked · simulated\n",
        )
    );

    let snapshot = Snapshot::inspect(dir).unwrap();
    let check = snapshot.current().unwrap();
    assert_eq!(old, check.owner);
    assert_eq!(digests.len(), 2);

    for (receipt, expected) in check.records.iter().zip(digests) {
        assert_eq!(digest(receipt.raw.as_bytes()), expected);
    }

    let home = Path::new(OsStr::from_bytes(&check.home));
    assert!(home.starts_with(dir.canonicalize().unwrap()) && home.is_dir());
    let mut replacement = Writer::open(dir).unwrap();
    let delayed = replacement.checkpoint(old, Fact::Received(Box::new(late)));
    assert!(matches!(delayed, Err(Error::Lost)));

    for observation in [
        SimulatedCleanup::UnknownIdentity,
        SimulatedCleanup::ReusedGroup,
        SimulatedCleanup::FilesRemain,
    ] {
        let refused = replacement.reconcile(&snapshot.tip, observation);
        assert!(matches!(refused, Err(Error::Held)));
    }

    drop(replacement);
    assert_eq!(Snapshot::inspect(dir).unwrap().tip, snapshot.tip);
    assert!(home.is_dir());
    four_starts_and_no_survivors(dir);
    println!("{first}4 starts before reopen · 4 after both reopens · late receipt refused");
    // The original guard owns this entire tree independently of the journal.
    root.close().unwrap();
}
