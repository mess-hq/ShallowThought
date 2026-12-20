//! Real CLI, daemon, terminal and evaluator processes. The fixture only uses
//! builtins of the runner's fixed /bin/sh and the test's private pseudo-terminals.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{Mode, OFlags, fcntl_getfl, fcntl_setfl, open};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_tho");
const RUN: [&str; 5] = ["run", "proposal.json", "--out", "result", "--detach"];
const STEPS: [&str; 5] = [
    "version",
    "baseline",
    "candidate",
    "baseline-time",
    "candidate-time",
];

const LAUNCHER: &str = r#"set -eu
step=version
if [ "$1" != version ]; then
    read -r step < implementation
    if [ "$1" = time ]; then step=$step-time; fi
fi
printf '%s\n' "$step" >> "$PATH/calls"
if [ "$step" = candidate ]; then
    exec 3<>"$PATH/gate"
    printf '%s\n' "$$" > "$PATH/candidate.pid"
    printf x >&3
    read -r release <&3
    if [ "$release" = orphan ]; then exit 0; fi
fi
case "$1" in
    version) printf 'fixture v1\n' ;;
    check)
        result='[2,1]'
        if [ "$step" = candidate ] && [ -f "$PATH/reject" ]; then result='[1,2]'; fi
        printf '[{"name":"order","after":[2,1,2],"actual":%s}]\n' "$result" ;;
    time) printf '{"nanoseconds":17}\n' ;;
esac
"#;

fn until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !condition() {
        assert!(Instant::now() < deadline, "checkpoint timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn success(output: Output) -> String {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn wait(child: &mut Child) {
    until(|| child.try_wait().unwrap().is_some());
}

fn read_frame(stream: &mut (impl Read + std::os::fd::AsFd)) -> String {
    fcntl_setfl(&*stream, fcntl_getfl(&*stream).unwrap() | OFlags::NONBLOCK).unwrap();
    let mut bytes = Vec::new();
    until(|| {
        let mut buf = [0; 4096];
        match stream.read(&mut buf) {
            Ok(0) => panic!("unexpected EOF: {}", String::from_utf8_lossy(&bytes)),
            Ok(n) => bytes.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("{e}: {}", String::from_utf8_lossy(&bytes)),
        }
        String::from_utf8_lossy(&bytes).contains("Detach with")
    });
    String::from_utf8(bytes).unwrap()
}

struct Fixture {
    _temp: tempfile::TempDir,
    dir: PathBuf,
    gate: File,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let dir = temp.path().canonicalize().unwrap();
        fs::create_dir(dir.join("fresh")).unwrap();
        for (name, bytes) in [
            ("proposal.json", r#"{"claim":"ordered","candidate":"impl"}"#),
            (
                "contract.json",
                r#"{"version":1,"baseline":"original","evaluator":"fixture","cases":[{"name":"order","input":[2,1,2],"expected":[2,1]}],"workload":{"iterations":1}}"#,
            ),
            ("impl", "candidate\n"),
            ("original", "baseline\n"),
            ("fixture", "fixture"),
            ("evaluate.sh", LAUNCHER),
            ("go", "unused"),
            ("mv", "unused"),
        ] {
            fs::write(dir.join(name), bytes).unwrap();
        }
        for tool in ["go", "mv"] {
            fs::set_permissions(dir.join(tool), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let (gate, slave) = pty();
        std::os::unix::fs::symlink(slave, dir.join("gate")).unwrap();
        fcntl_setfl(&gate, fcntl_getfl(&gate).unwrap() | OFlags::NONBLOCK).unwrap();
        Self {
            _temp: temp,
            dir,
            gate,
        }
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.env_clear()
            .current_dir(&self.dir)
            .env("HOME", &self.dir)
            .env("PATH", &self.dir)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
    fn ok(&self, args: &[&str]) -> String {
        success(self.cmd(args).output().unwrap())
    }
    fn fail(&self, args: &[&str], expected: &str) {
        let output = self.cmd(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            output.stdout.is_empty() && String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
    }
    fn start(&self) {
        assert!(self.ok(&["daemon", "start"]).contains("ready"));
    }
    fn stop(&self) {
        assert!(self.ok(&["daemon", "stop"]).contains("stopped"));
    }
    fn status(&self, id: &str) -> Value {
        serde_json::from_str(&self.ok(&["status", id, "--json"])).unwrap()
    }
    fn list(&self) -> Vec<Value> {
        let output = self
            .cmd(&["list", "--json"])
            .current_dir(self.dir.join("fresh"))
            .env_remove("PATH")
            .output()
            .unwrap();
        serde_json::from_str(&success(output)).unwrap()
    }
    fn calls(&self, count: usize) {
        let text = fs::read_to_string(self.dir.join("calls")).unwrap_or_default();
        assert_eq!(text.lines().collect::<Vec<_>>(), STEPS[..count]);
    }
    fn wait_for_candidate(&self) {
        // A reused PTY may still echo the previous release line.
        let mut byte = [0];
        until(|| matches!((&self.gate).read(&mut byte), Ok(1)) && byte[0] == b'x');
    }
    fn active(&self) {
        self.wait_for_candidate();
        self.calls(3);
    }
    fn release(&self) {
        (&self.gate).write_all(b"go\n").unwrap();
    }
    fn settled(&self) {
        until(|| match (&self.gate).read(&mut [0; 64]) {
            Ok(n) => n == 0,
            Err(e) => e.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()),
        });
    }
    fn state(&self, id: &str, state: &str) -> Value {
        until(|| self.status(id)["state"] == state);
        self.status(id)
    }
    fn attach(&self, id: &str) -> Child {
        let mut child = self.cmd(&["attach", id]).spawn().unwrap();
        let view = read_frame(child.stdout.as_mut().unwrap());
        assert!(view.contains(id) && view.contains("candidate"), "{view}");
        child
    }
    fn begin(&self) -> String {
        self.start();
        let id = self.ok(&RUN);
        self.active();
        id
    }
    fn same(&self, name: &str, before: &Value, after: &Value, count: usize) {
        assert_eq!(before["run_id"], after["run_id"]);
        assert_eq!(before["deadline_unix_ms"], after["deadline_unix_ms"]);
        assert_eq!(before["outstanding"]["id"], after["completed"][2]["id"]);
        self.calls(count);
        println!(
            "{name}: {} -> {}, candidate {} -> {}, deadline {} -> {}, calls 3 -> {count}, result {}",
            before["run_id"],
            after["run_id"],
            before["outstanding"]["id"],
            after["completed"][2]["id"],
            before["deadline_unix_ms"],
            after["deadline_unix_ms"],
            after["result"]
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Release our own barrier even on a failed assertion.
        let _ = (&self.gate).write_all(b"end\n");
        for _ in 0..100 {
            if !self.dir.join(".tho/daemon.sock").exists() {
                break;
            }
            if let Ok(o) = self.cmd(&["daemon", "stop"]).output()
                && (o.status.success() || !String::from_utf8_lossy(&o.stderr).contains("busy"))
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

// Become a real controlling session, then replace this shell stand-in with
// the attached client. Closing the master hangs up its foreground group.
#[test]
fn terminal_session() {
    if std::env::var_os("THO_TEST_TTY").is_none() {
        return;
    }
    rustix::process::setsid().unwrap();
    rustix::process::ioctl_tiocsctty(io::stdin()).unwrap();
    assert!(
        Command::new(BIN)
            .args(["daemon", "start"])
            .status()
            .unwrap()
            .success()
    );
    let id = success(Command::new(BIN).args(RUN).output().unwrap());
    panic!("{}", Command::new(BIN).args(["attach", &id]).exec());
}

fn pty() -> (File, PathBuf) {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, vec![]).unwrap();
    (
        master.into(),
        Path::new(std::ffi::OsStr::from_bytes(name.as_bytes())).to_owned(),
    )
}

fn terminal(f: &Fixture) -> (File, Child) {
    let (master, path) = pty();
    let slave = File::from(
        open(
            path,
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap(),
    );
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "terminal_session", "--nocapture"])
        .current_dir(&f.dir)
        .env_clear()
        .env("HOME", &f.dir)
        .env("PATH", &f.dir)
        .env("THO_TEST_TTY", "1")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .spawn()
        .unwrap();
    (master, child)
}

#[test]
fn terminal_loss_and_killed_view_leave_the_same_attempt_running() {
    let f = Fixture::new();
    let (mut terminal, mut session) = terminal(&f);
    let first = read_frame(&mut terminal);
    f.active();
    let before = f.list().pop().unwrap();
    let id = before["run_id"].as_str().unwrap();
    assert!(first.contains(id));
    drop(terminal);
    wait(&mut session);
    let mut view = f.attach(id);
    view.kill().unwrap();
    assert!(!view.wait().unwrap().success());
    let fresh = f.list().pop().unwrap();
    assert_eq!(before["run_id"], fresh["run_id"]);
    assert_eq!(before["outstanding"], fresh["outstanding"]);
    assert_eq!(before["deadline_unix_ms"], fresh["deadline_unix_ms"]);
    assert_eq!(fresh["outstanding"]["step"], "candidate");
    f.calls(3);
    // No client at release or through publication. Observe the rename outside tho.
    f.release();
    until(|| f.dir.join("result/record.sha256").exists());
    f.settled();
    let after = f.state(id, "finished");
    assert_eq!(after["result"], "passed");
    f.same("PTY hangup + SIGKILL", &before, &after, 5);
    f.stop();
}

#[test]
fn stalled_and_disconnected_observers_do_not_delay_completion() {
    let f = Fixture::new();
    let id = f.begin();
    let before = f.status(&id);
    let mut first = f.attach(&id);
    let mut second = f.attach(&id);
    kill_process(Pid::from_child(&second), Signal::STOP).unwrap();
    kill_process(Pid::from_child(&first), Signal::INT).unwrap();
    wait(&mut first);
    assert!(first.wait().unwrap().success());
    let mut broken = f.attach(&id);
    drop(broken.stdout.take());
    wait(&mut broken);
    let mut partial = UnixStream::connect(f.dir.join(".tho/daemon.sock")).unwrap();
    partial.write_all(b"{").unwrap();
    f.fail(&["daemon", "stop"], "busy");
    f.release();
    until(|| f.dir.join("result/record.json").exists());
    let after = f.state(&id, "finished");
    kill_process(Pid::from_child(&second), Signal::CONT).unwrap();
    wait(&mut second);
    assert!(second.wait().unwrap().success());
    f.same("two observers", &before, &after, 5);
    assert_eq!(after["result"], "passed");
    f.stop();
}

fn pause(f: &Fixture, id: &str) -> Value {
    let before = f.status(id);
    f.ok(&["pause", id]);
    f.ok(&["pause", id]);
    let pending = f.status(id);
    assert_eq!(pending["state"], "pause_pending");
    assert_eq!(pending["outstanding"], before["outstanding"]);
    f.release();
    f.settled();
    before
}

const EXTRA: [&str; 5] = ["run", "proposal.json", "--out", "other", "--detach"];

#[test]
fn durable_pause_and_racing_trusted_resumes() {
    let f = Fixture::new();
    let id = f.begin();
    let before = pause(&f, &id);
    let paused = f.state(&id, "paused");
    assert_eq!(paused["required"], "baseline-time");
    assert_eq!(paused["completed"].as_array().unwrap().len(), 3);
    f.calls(3);
    f.fail(&EXTRA, "busy");
    f.stop();
    f.fail(&["resume", "--trust-local", "result"], "managed run");
    assert_eq!(f.status("result")["run_id"], id);
    f.start();
    let after_restart = f.status(&id);
    assert_eq!(after_restart["state"], "paused");
    assert_eq!(paused["completed"], after_restart["completed"]);
    assert_eq!(
        before["deadline_unix_ms"],
        after_restart["deadline_unix_ms"]
    );
    f.fail(&EXTRA, "busy");
    assert!(f.ok(&["attach", &id]).contains("paused"));
    let mut no_trust = UnixStream::connect(f.dir.join(".tho/daemon.sock")).unwrap();
    writeln!(
        no_trust,
        "{}",
        serde_json::json!({"control":{
            "id":id,"action":{"resume":{"trust_local":false}}
        }})
    )
    .unwrap();
    let mut diagnostic = String::new();
    no_trust.read_to_string(&mut diagnostic).unwrap();
    assert!(diagnostic.contains("--trust-local"));
    assert_eq!(f.status(&id)["state"], "paused");
    let resume = ["resume", "--trust-local", &id];
    for tool in ["go", "mv"] {
        fs::write(f.dir.join(tool), "changed").unwrap();
        f.fail(&resume, "incompatible");
        assert_eq!(f.status(&id)["state"], "paused");
        fs::write(f.dir.join(tool), "unused").unwrap();
    }
    fs::remove_file(f.dir.join("impl")).unwrap();
    f.calls(3);
    let a = f.cmd(&resume).spawn().unwrap();
    let b = f.cmd(&resume).spawn().unwrap();
    success(a.wait_with_output().unwrap());
    success(b.wait_with_output().unwrap());
    let end = f.state(&id, "finished");
    assert_eq!(end["result"], "passed");
    assert_eq!(
        &end["completed"].as_array().unwrap()[..3],
        paused["completed"].as_array().unwrap()
    );
    f.ok(&resume);
    f.same("paused, restart, two resumes", &before, &end, 5);
    f.stop();
}

#[test]
fn a_paused_counterexample_publishes_without_timings() {
    let f = Fixture::new();
    File::create(f.dir.join("reject")).unwrap();
    let id = f.begin();
    let before = pause(&f, &id);
    let end = f.state(&id, "finished");
    assert_eq!(end["result"], "rejected");
    assert!(end["latest"].as_str().unwrap().contains("order"));
    f.stop();
    f.start();
    f.ok(&["resume", "--trust-local", &id]);
    f.ok(&["cancel", &id]);
    assert_eq!(f.status(&id)["result"], "rejected");
    f.same("paused rejection", &before, &end, 3);
    f.stop();
}

#[test]
fn cancellation_reaps_the_group_and_survives_restart() {
    let f = Fixture::new();
    let id = f.begin();
    let before = f.status(&id);
    f.ok(&["cancel", &id]);
    f.settled();
    let cancelled = f.state(&id, "cancelled");
    assert_eq!(cancelled["cleanup"], "confirmed");
    assert_eq!(cancelled["cancel_requested"], true);
    assert_eq!(cancelled["completed"][2]["status"], "cancelled");
    assert_eq!(cancelled["result"], "unresolved");
    f.stop();
    f.start();
    for _ in 0..2 {
        f.ok(&["cancel", &id]);
        f.fail(&["resume", "--trust-local", &id], "cancelled");
        assert_eq!(f.status(&id)["state"], "cancelled");
        assert_eq!(f.ok(&RUN), id);
    }
    f.same("cancelled", &before, &f.status(&id), 3);
    f.stop();
}

#[test]
fn competing_starts_and_lost_submission_reply() {
    let f = Fixture::new();
    let launch = || f.cmd(&["daemon", "start"]).spawn().unwrap();
    let a = launch();
    let b = launch();
    let mut replies = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
    replies.sort_by_key(|r| r.status.code());
    assert_eq!(replies[0].status.code(), Some(0), "{replies:?}");
    assert_eq!(replies[1].status.code(), Some(1), "{replies:?}");
    assert!(String::from_utf8_lossy(&replies[1].stderr).contains("already"));
    // Close the socket without consuming the daemon's acceptance reply.
    let mut lost = UnixStream::connect(f.dir.join(".tho/daemon.sock")).unwrap();
    writeln!(
        lost,
        "{}",
        serde_json::json!({"submit":{
            "submission":f.dir.join("proposal.json"),"out":f.dir.join("result")
        }})
    )
    .unwrap();
    drop(lost);
    f.active();
    let entries = f.list();
    assert_eq!(entries.len(), 1);
    let before = &entries[0];
    let id = before["run_id"].as_str().unwrap();
    let receipt: Value = serde_json::from_str(&f.ok(&[
        "run",
        "./proposal.json",
        "--out",
        "fresh/../result",
        "--detach",
        "--json",
    ]))
    .unwrap();
    assert_eq!(receipt["accepted"], true);
    assert_eq!(receipt["run_id"], id);
    assert_eq!(receipt["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(before["outstanding"], f.status(id)["outstanding"]);
    assert_eq!(f.list().len(), 1);
    f.fail(&EXTRA, "busy");
    fs::write(f.dir.join("fixture"), "other").unwrap();
    f.fail(&RUN, "conflicting");
    fs::write(f.dir.join("fixture"), "fixture").unwrap();
    f.calls(3);
    f.release();
    let end = f.state(id, "finished");
    assert_eq!(f.ok(&RUN), id);
    f.same(
        "competing starts, lost reply, duplicate submission",
        before,
        &end,
        5,
    );
    f.stop();
}

#[test]
#[ignore = "explicit wall-clock qualification of the full five-minute budget"]
fn paused_wall_clock_expiry() {
    let f = Fixture::new();
    let id = f.begin();
    let before = pause(&f, &id);
    let paused = f.state(&id, "paused");
    f.stop();
    thread::sleep(Duration::from_secs(2));
    f.start();
    let restarted = f.status(&id);
    assert_eq!(restarted["deadline_unix_ms"], paused["deadline_unix_ms"]);
    assert!(
        restarted["remaining_ms"].as_u64().unwrap() + 1900
            < paused["remaining_ms"].as_u64().unwrap()
    );
    thread::sleep(Duration::from_millis(
        restarted["remaining_ms"].as_u64().unwrap() + 500,
    ));
    until(|| f.dir.join("result/record.json").is_file());
    let end = f.status(&id);
    assert_eq!(end["result"], "unresolved");
    assert_eq!(end["state"], "expired");
    assert_eq!(end["remaining_ms"], 0);
    f.stop();
    f.start();
    f.fail(&["resume", "--trust-local", &id], "timeout");
    assert_eq!(f.status(&id)["result"], "unresolved");
    f.same("300s elapsed during pause and downtime", &before, &end, 3);
    f.stop();
}

fn serve(f: &Fixture) -> Child {
    let mut child = f.cmd(&["daemon", "serve"]).spawn().unwrap();
    until(|| {
        assert!(child.try_wait().unwrap().is_none());
        f.cmd(&["list", "--json"])
            .output()
            .unwrap()
            .status
            .success()
    });
    child
}

#[test]
fn live_attempt_outlives_the_daemon_and_blocks_the_slot() {
    // Keep Linux subreaping private to this one process and its own children.
    if std::env::var_os("THO_ORPHAN_TEST").is_none() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "live_attempt_outlives_the_daemon_and_blocks_the_slot",
                "--nocapture",
            ])
            .env_clear()
            .env("THO_ORPHAN_TEST", "1")
            .output()
            .unwrap();
        println!("{}", success(output));
        return;
    }
    #[cfg(target_os = "linux")]
    rustix::process::set_child_subreaper(Some(rustix::process::getpid())).unwrap();
    let f = Fixture::new();
    let mut owner = serve(&f);
    let id = f.ok(&RUN);
    f.active();
    let before = f.status(&id);
    let mut view = f.attach(&id);
    owner.kill().unwrap();
    assert!(!owner.wait().unwrap().success());
    wait(&mut view);
    let stale = view.wait_with_output().unwrap();
    assert_eq!(stale.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&stale.stderr).contains("stale"));
    let scratch = fs::read_dir(f.dir.join(".result.tho"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    let mut restarted = serve(&f);
    let entry = f.list().pop().unwrap();
    assert_eq!(entry["run_id"], id);
    assert_eq!(entry["outstanding"], before["outstanding"]);
    assert_eq!(entry["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(entry["cleanup"], "unconfirmed");
    assert_eq!(entry["state"], "blocked");
    assert!(
        (&f.gate)
            .read(&mut [0])
            .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
    );
    f.fail(&["resume", "--trust-local", &id], "completion unknown");
    f.fail(&EXTRA, "busy");
    f.fail(&["resume", "--trust-local", "result"], "managed run");
    assert!(scratch.exists());
    f.calls(3);
    // Exit without writing a result into the dead owner's pipe.
    (&f.gate).write_all(b"orphan\n").unwrap();
    f.settled();
    #[cfg(target_os = "linux")]
    {
        use rustix::process::{WaitOptions, waitpid};
        // The adopted evaluator leads a different process group. Wait only
        // for the fixture's child, leaving the replacement daemon alone.
        let pid = fs::read_to_string(f.dir.join("candidate.pid")).unwrap();
        let pid = Pid::from_raw(pid.trim().parse().unwrap()).unwrap();
        let (_, exit) = waitpid(Some(pid), WaitOptions::empty()).unwrap().unwrap();
        assert_eq!(exit.exit_status(), Some(0));
    }
    for _ in 0..2 {
        f.ok(&["cancel", &id]);
        f.fail(&["resume", "--trust-local", &id], "completion unknown");
        f.fail(&EXTRA, "busy");
        let status = f.status(&id);
        assert_eq!(status["outstanding"], before["outstanding"]);
        assert_eq!(status["cleanup"], "unconfirmed");
        assert_eq!(status["cancel_requested"], true);
        assert!(scratch.exists());
        f.stop();
        assert!(restarted.wait().unwrap().success());
        restarted = serve(&f);
    }
    let end = f.status(&id);
    assert_eq!(end["state"], "blocked");
    assert_eq!(end["cancel_requested"], true);
    assert_eq!(end["completed"].as_array().unwrap().len(), 2);
    f.calls(3);
    println!(
        "daemon SIGKILL: {} -> {}, outstanding {} -> {}, deadline {} -> {}, 3 calls, 2 committed, cleanup {}, second run busy",
        before["run_id"],
        end["run_id"],
        before["attempt_id"],
        end["attempt_id"],
        before["deadline_unix_ms"],
        end["deadline_unix_ms"],
        end["cleanup"]
    );
    f.stop();
    assert!(restarted.wait().unwrap().success());
}

#[test]
fn old_id_cannot_control_a_replacement_at_the_same_path() {
    let f = Fixture::new();
    let old = f.begin();
    f.release();
    f.settled();
    f.state(&old, "finished");
    f.stop();
    for path in ["result", ".result.tho"] {
        fs::rename(f.dir.join(path), f.dir.join("fresh").join(path)).unwrap();
    }
    f.start();
    f.fail(&["status", &old], "missing");
    f.fail(&EXTRA, "busy");
    assert!(f.list()[0]["diagnostic"].is_string());
    f.stop();
    fs::rename(f.dir.join(".tho"), f.dir.join("first")).unwrap();
    fs::remove_file(f.dir.join("calls")).unwrap();
    let new = f.begin();
    assert_ne!(old, new);
    pause(&f, &new);
    f.state(&new, "paused");
    f.stop();
    fs::rename(f.dir.join(".tho"), f.dir.join("second")).unwrap();
    fs::rename(f.dir.join("first"), f.dir.join(".tho")).unwrap();
    f.start();
    for args in [
        vec!["cancel", &old],
        vec!["pause", &old],
        vec!["resume", "--trust-local", &old],
    ] {
        f.fail(&args, "identity");
    }
    assert_eq!(f.status("result")["run_id"], new);
    f.stop();
    fs::rename(f.dir.join(".tho"), f.dir.join("first")).unwrap();
    fs::rename(f.dir.join("second"), f.dir.join(".tho")).unwrap();
    f.start();
    assert_eq!(f.status(&new)["state"], "paused");
    f.ok(&["resume", "--trust-local", &new]);
    f.state(&new, "finished");
    f.calls(5);
    f.stop();
}

#[test]
fn list_pages_are_exclusive_and_stable_across_new_submissions() {
    let f = Fixture::new();
    f.start();
    assert!(f.list().is_empty());
    for limit in [0, 101] {
        let mut raw = UnixStream::connect(f.dir.join(".tho/daemon.sock")).unwrap();
        writeln!(raw, "{}", serde_json::json!({"list":{"limit":limit}})).unwrap();
        let reply: Value = serde_json::from_reader(raw).unwrap();
        assert!(
            reply["Error"].as_str().unwrap().contains("limit"),
            "{reply}"
        );
    }
    f.fail(
        &["list", "--before", "run-0123456789abcdef0123456789abcdef"],
        "unknown",
    );
    let submit = |out: &str| {
        let id = f.ok(&["run", "proposal.json", "--out", out, "--detach"]);
        f.wait_for_candidate();
        f.release();
        f.state(&id, "finished");
        id
    };
    let a = submit("first");
    let b = submit("second");
    let c = submit("third");
    let page = |before: &str| -> Vec<Value> {
        serde_json::from_str(&f.ok(&["list", "--limit", "2", "--before", before, "--json"]))
            .unwrap()
    };
    let first: Vec<Value> =
        serde_json::from_str(&f.ok(&["list", "--limit", "2", "--json"])).unwrap();
    assert_eq!(first, [f.status(&c), f.status(&b)]);
    assert!(
        f.ok(&["list", "--limit", "2"])
            .contains(&format!("tho list --limit 2 --before {b}"))
    );
    let d = submit("fourth");
    assert_eq!(page(&b), [f.status(&a)]);
    assert!(page(&a).is_empty());
    assert_eq!(page(&c), [f.status(&b), f.status(&a)]);
    assert!(
        !f.ok(&["list", "--limit", "2", "--before", &c])
            .contains("--before")
    );
    assert_eq!(f.list()[0]["run_id"], d);
    f.stop();
}

#[test]
fn large_history_keeps_unavailable_runs_discoverable_and_controls_responsive() {
    let f = Fixture::new();
    let id = f.begin();
    // A full listing would exceed the 8 MiB response cap even counting
    // only the destination and its repetition in the missing-run diagnostic.
    let mut parent = f.dir.clone();
    for _ in 0..4 {
        parent.push("x".repeat(180));
    }
    fs::create_dir_all(&parent).unwrap();
    const COUNT: usize = 6000;
    let key = |n: usize| format!("run-{n:032x}");
    let mut db = rusqlite::Connection::open(f.dir.join(".tho/runs.sqlite3")).unwrap();
    let tx = db.transaction().unwrap();
    {
        let mut insert = tx.prepare("INSERT INTO runs VALUES (?,?,0)").unwrap();
        for n in 1..=COUNT {
            insert
                .execute((key(n), parent.join(n.to_string()).to_str().unwrap()))
                .unwrap();
        }
    }
    tx.commit().unwrap();
    let recent = f.list();
    assert_eq!(recent.len(), 25);
    for (offset, entry) in recent.iter().enumerate() {
        assert_eq!(entry["run_id"], key(COUNT - offset));
        assert!(entry["diagnostic"].is_string());
        assert!(serde_json::to_vec(entry).unwrap().len() * COUNT > 8 * 1024 * 1024);
    }
    // Leave a large response unread while another client controls the worker.
    let mut stalled = UnixStream::connect(f.dir.join(".tho/daemon.sock")).unwrap();
    stalled
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    writeln!(stalled, "{}", serde_json::json!({"list":{"limit":100}})).unwrap();
    let mut start = [0; 8];
    stalled.read_exact(&mut start).unwrap();
    assert_eq!(&start, b"{\"List\":");
    f.ok(&["pause", &id]);
    assert_eq!(f.status(&id)["state"], "pause_pending");
    let last: Vec<Value> =
        serde_json::from_str(&f.ok(&["list", "--before", &key(2), "--json"])).unwrap();
    assert_eq!(last.len(), 2);
    assert_eq!(last[0]["run_id"], key(1));
    assert_eq!(last[1]["run_id"], id);
    assert_eq!(last[1]["state"], "pause_pending");
    f.ok(&["cancel", &id]);
    f.state(&id, "cancelled");
    f.calls(3);
    f.fail(&EXTRA, "busy");
    f.stop();
}

#[test]
fn service_is_explicit_and_never_replaces_an_unrelated_file() {
    let f = Fixture::new();
    let dir = f.dir.join(".tho");
    f.fail(&["list"], "daemon start");
    f.fail(&RUN, "daemon start");
    assert!(!dir.exists());
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    f.fail(&["daemon", "start"], "private");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let file = dir.join("daemon.sock");
    fs::write(&file, "keep").unwrap();
    f.fail(&["daemon", "start"], "non-socket");
    assert_eq!(fs::read_to_string(file).unwrap(), "keep");
}

#[test]
#[ignore = "explicit Go qualification with logging wrapper and portable replay"]
fn managed_go() {
    for (name, count, verdict) in [("ordered", 5, "passed"), ("sorted", 3, "rejected")] {
        let f = Fixture::new();
        for file in fs::read_dir("examples/dedup").unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), f.dir.join(file.file_name())).unwrap();
        }
        fs::remove_file(f.dir.join("mv")).unwrap();
        fs::write(
            f.dir.join("go"),
            r#"#!/bin/sh
set -eu
root=${0%/*}
step=version
if [ "$1" = run ]; then
    step=candidate
    while read -r line; do
        if [ "$line" = next: ]; then step=baseline; fi
    done < implementation.go
    if [ "$5" = time ]; then step=$step-time; fi
fi
if [ "$step" = candidate ]; then
    exec 3<>"$root/gate"
    printf x >&3
    read -r release <&3
    exec 3>&-
fi
printf '%s\n' "$step" >> "$root/calls"
PATH=${PATH#*:}
export PATH
exec go "$@"
"#,
        )
        .unwrap();
        let start = || {
            let path = format!("{}:{}", f.dir.display(), std::env::var("PATH").unwrap());
            success(
                f.cmd(&["daemon", "start"])
                    .env("PATH", path)
                    .output()
                    .unwrap(),
            )
        };
        start();
        let id = f.ok(&[
            "run",
            &format!("{name}.json"),
            "--out",
            "result",
            "--detach",
        ]);
        let limit = Instant::now() + Duration::from_secs(300);
        while !matches!((&f.gate).read(&mut [0]), Ok(1)) {
            let snapshot = f.status(&id);
            assert!(
                Instant::now() < limit && snapshot["result"].is_null(),
                "{snapshot}"
            );
            thread::sleep(Duration::from_millis(100));
        }
        let before = f.list().pop().unwrap();
        assert_eq!(before["outstanding"]["step"], "candidate");
        f.calls(2);
        f.ok(&["pause", &id]);
        f.release();
        let settled = f.state(&id, if count == 5 { "paused" } else { "finished" });
        assert_eq!(settled["completed"].as_array().unwrap().len(), 3);
        f.calls(3);
        f.stop();
        start();
        f.calls(3);
        f.ok(&["resume", "--trust-local", &id]);
        let end = f.state(&id, "finished");
        assert_eq!(end["result"], verdict);
        f.same(&format!("Go {name} before replay"), &before, &end, count);
        println!("{name} independently logged {:?}", &STEPS[..count]);
        f.stop();
        let portable = tempfile::tempdir().unwrap();
        fs::copy(BIN, portable.path().join("tho")).unwrap();
        let copy = portable.path().join(name);
        fs::create_dir(&copy).unwrap();
        for file in fs::read_dir(f.dir.join("result")).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), copy.join(file.file_name())).unwrap();
        }
        let record: Value =
            serde_json::from_slice(&fs::read(copy.join("record.json")).unwrap()).unwrap();
        assert_eq!(record["version"], 1);
        assert_eq!(record["attempts"].as_array().unwrap().len(), count);
        println!("build {}", record["tho"]);
        let originals = f.dir.clone();
        drop(f);
        assert!(!originals.exists());
        let message = success(
            Command::new(portable.path().join("tho"))
                .current_dir(portable.path())
                .env_clear()
                .env("HOME", portable.path())
                .env("PATH", std::env::var_os("PATH").unwrap())
                .args(["replay", "--trust-local", name])
                .output()
                .unwrap(),
        );
        assert!(message.contains("REPLAY AGREES") && message.contains(&verdict.to_uppercase()));
        println!("{message}");
    }
}

#[test]
fn terminal_quit_and_racing_controls_never_reopen_cancellation() {
    let f = Fixture::new();
    let id = f.begin();
    let before = f.status(&id);
    let (mut master, path) = pty();
    let input = File::from(
        open(
            path,
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap(),
    );
    let mut view = f.cmd(&["attach", &id]).stdin(input).spawn().unwrap();
    let text = read_frame(view.stdout.as_mut().unwrap());
    assert!(text.contains("q then Enter"));
    assert!(text.contains(before["attempt_id"].as_str().unwrap()));
    assert!(text.contains(&before["deadline_unix_ms"].to_string()));
    master.write_all(b"q\n").unwrap();
    wait(&mut view);
    assert!(view.wait().unwrap().success());
    assert_eq!(f.status(&id)["outstanding"], before["outstanding"]);
    let pause = f.cmd(&["pause", &id]).spawn().unwrap();
    let cancel = f.cmd(&["cancel", &id]).spawn().unwrap();
    let resume = f.cmd(&["resume", "--trust-local", &id]).spawn().unwrap();
    success(pause.wait_with_output().unwrap());
    success(cancel.wait_with_output().unwrap());
    let response = resume.wait_with_output().unwrap();
    if !response.status.success() {
        let reason = String::from_utf8_lossy(&response.stderr);
        assert!(
            reason.contains("pause pending") || reason.contains("cancel"),
            "{reason}"
        );
    }
    f.settled();
    let end = f.state(&id, "cancelled");
    assert!(end["cancel_requested"].as_bool().unwrap());
    f.stop();
    f.start();
    f.fail(&["resume", "--trust-local", &id], "cancelled");
    assert_eq!(end, f.status(&id));
    f.same("quit and competing controls", &before, &end, 3);
    f.stop();
}
