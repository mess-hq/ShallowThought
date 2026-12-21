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
    if [ "$step" = 'package main' ]; then step=candidate; fi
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
    read_until(stream, "Detach with")
}

fn read_until(stream: &mut (impl Read + std::os::fd::AsFd), marker: &str) -> String {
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

        String::from_utf8_lossy(&bytes).contains(marker)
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
        self.cmd_with(Path::new(BIN), args)
    }

    fn cmd_with(&self, bin: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(bin);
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

    fn wire(&self, request: Value) -> Value {
        let marker: Value =
            serde_json::from_slice(&fs::read(self.dir.join(".tho/daemon.identity")).unwrap())
                .unwrap();
        serde_json::json!({"instance":marker["instance"],"request":request})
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
    let args = std::env::var("THO_TEST_TTY").unwrap();
    panic!("{}", Command::new(BIN).args(args.split_whitespace()).exec());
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

fn terminal(f: &Fixture, args: &str) -> (File, Child) {
    terminal_with_path(f, args, f.dir.as_os_str())
}

fn terminal_pair() -> (File, File) {
    let (master, path) = pty();
    let slave = File::from(
        open(
            path,
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap(),
    );
    (master, slave)
}

fn terminal_with_path(f: &Fixture, args: &str, search: &std::ffi::OsStr) -> (File, Child) {
    let (master, slave) = terminal_pair();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "terminal_session", "--nocapture"])
        .current_dir(&f.dir)
        .env_clear()
        .env("HOME", &f.dir)
        .env("PATH", search)
        .env("THO_TEST_TTY", args)
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave)
        .spawn()
        .unwrap();
    (master, child)
}

#[test]
fn closing_a_named_terminal_keeps_the_accepted_plan_and_attempt() {
    let f = Fixture::new();

    for (file, text) in [
        (
            "tho.toml",
            r#"version=1
name="fixture"
source="."
[campaigns]
ordered="ordered.toml"
[evaluators]
shared="shared.toml""#,
        ),
        (
            "ordered.toml",
            "version=1\nclaim='ordered'\ncandidate='impl'\nevaluator='shared'",
        ),
        ("shared.toml", "version=1\ncontract='contract.json'"),
        ("operator.toml", "version=1\nmax_elapsed_seconds=120"),
    ] {
        fs::write(f.dir.join(file), text).unwrap();
    }

    let preview: Value = serde_json::from_str(&f.ok(&[
        "plan",
        "ordered",
        "--environment",
        "operator.toml",
        "--json",
    ]))
    .unwrap();
    let (mut terminal, mut client) =
        terminal(&f, "run ordered --environment operator.toml --out ordered");
    let frame = read_frame(&mut terminal);
    assert!(
        frame.contains(preview["plan_id"].as_str().unwrap()),
        "{frame}"
    );
    f.active();
    let before = f.list().pop().unwrap();
    let id = before["run_id"].as_str().unwrap();
    assert_eq!(before["plan_id"], preview["plan_id"]);
    assert_eq!(
        before["elapsed_ms"].as_u64().unwrap() + before["remaining_ms"].as_u64().unwrap(),
        120_000
    );
    drop(terminal);
    wait(&mut client);
    assert_eq!(f.status(id)["outstanding"], before["outstanding"]);
    f.release();
    let after = f.state(id, "finished");
    assert_eq!(after["plan_id"], preview["plan_id"]);
    assert_eq!(after["result"], "passed");
    // The published directory now has the campaign name. It cannot be a
    // legacy submission and must not interfere with receipt recovery.
    assert_eq!(
        f.ok(&[
            "run",
            "ordered",
            "--environment",
            "operator.toml",
            "--out",
            "ordered",
            "--detach"
        ]),
        id
    );
    f.same("named terminal hangup", &before, &after, 5);
    f.stop();
}

#[test]
fn terminal_loss_and_killed_view_leave_the_same_attempt_running() {
    let f = Fixture::new();
    let (mut terminal, mut session) = terminal(&f, "run proposal.json --out result");
    let first = read_frame(&mut terminal);
    assert!(
        first.contains("Accepted run-")
            && first.contains("tho cancel run-")
            && !first.contains("daemon"),
        "{first}"
    );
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
        f.wire(serde_json::json!({"control":{
            "id":id,"action":{"resume":{"trust_local":false}},"path":[]
        }}))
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
fn competing_starts_and_identical_submissions() {
    let f = Fixture::new();
    let clients: Vec<_> = (0..6)
        .map(|i| {
            let args = if i < 2 {
                &["daemon", "start"][..]
            } else {
                &RUN
            };
            f.cmd(args).spawn().unwrap()
        })
        .collect();
    let receipts: Vec<_> = clients
        .into_iter()
        .map(|child| success(child.wait_with_output().unwrap()))
        .collect();
    assert_eq!(receipts[0], receipts[1]);
    assert_eq!(receipts[0], f.ok(&["daemon", "status"]));
    assert!(receipts[2..].iter().all(|r| r == &receipts[2]));
    println!("concurrent starts and submissions: {receipts:?}");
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
    f.same("competing starts, duplicate submission", before, &end, 5);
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
    f.stop();
    thread::sleep(Duration::from_millis(
        restarted["remaining_ms"].as_u64().unwrap() + 500,
    ));
    assert_eq!(f.status(&id)["service_health"], "offline");
    assert!(!f.dir.join("result").exists());
    f.ok(&["attach", &id]);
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
    // Polling status before bind can take the directory lock away from
    // this single serve process. Wait for its marker, then prove readiness.
    let marker = f.dir.join(".tho/daemon.identity");
    let previous = fs::read(&marker).ok();
    let mut child = f.cmd(&["daemon", "serve"]).spawn().unwrap();
    until(|| {
        assert!(child.try_wait().unwrap().is_none());
        fs::read(&marker).ok() != previous
    });
    assert_eq!(
        f.ok(&["daemon", "status"]),
        format!("daemon ready (pid {})", child.id())
    );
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
    let offline = f.list().pop().unwrap();
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["outstanding"], before["outstanding"]);
    assert!(f.ok(&["attach", &id]).contains("completion unknown"));
    let entry = f.list().pop().unwrap();
    assert_eq!(entry["service_health"], "ready");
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
        reap_replacement();
        f.ok(&["attach", &id]);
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
    reap_replacement();
}

// The private subreaper has already waited for the evaluator and only has
// one adopted process left, an automatically started session leader.
fn reap_replacement() {
    #[cfg(target_os = "linux")]
    {
        let (_, status) = rustix::process::wait(rustix::process::WaitOptions::empty())
            .unwrap()
            .unwrap();
        assert_eq!(status.exit_status(), Some(0));
    }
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
        writeln!(
            raw,
            "{}",
            f.wire(serde_json::json!({"list":{"limit":limit,"watch":false}}))
        )
        .unwrap();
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
    writeln!(
        stalled,
        "{}",
        f.wire(serde_json::json!({"list":{"limit":100,"watch":false}}))
    )
    .unwrap();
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
fn cold_submission_releases_inherited_locks_and_pipe_writers() {
    let f = Fixture::new();
    let lock = File::create_new(f.dir.join("lock")).unwrap();
    lock.lock().unwrap();
    let (mut reader, writer) = io::pipe().unwrap();
    // Simulate a caller keeping a lock and a pipeline open on extra descriptors.
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            r#"exec 8<&0 9>&1; exec "$@" </dev/null >receipt"#,
            "wrapper",
            BIN,
        ])
        .args(RUN)
        .env_clear()
        .env("HOME", &f.dir)
        .env("PATH", &f.dir)
        .current_dir(&f.dir)
        .stdin(lock)
        .stdout(writer)
        .spawn()
        .unwrap();
    wait(&mut child);
    assert!(child.wait().unwrap().success());
    let id = fs::read_to_string(f.dir.join("receipt")).unwrap();
    f.active();
    let probe = File::open(f.dir.join("lock")).unwrap();
    probe.try_lock().unwrap();
    fcntl_setfl(&reader, fcntl_getfl(&reader).unwrap() | OFlags::NONBLOCK).unwrap();
    assert_eq!(reader.read(&mut [0]).unwrap(), 0);
    assert!(f.ok(&["daemon", "status"]).contains("ready"));
    f.release();
    f.state(id.trim(), "finished");
    f.stop();
}

#[test]
fn failed_marker_installation_allows_a_fresh_start() {
    let f = Fixture::new();
    let home = f.dir.join(".tho");
    fs::create_dir(&home).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    let marker = home.join("daemon.identity");
    fs::create_dir(&marker).unwrap();
    f.fail(&["daemon", "start"], "could not start experiment owner");
    assert!(!home.join("daemon.sock").exists());
    fs::remove_dir(marker).unwrap();
    f.start();
    f.stop();
}

#[test]
fn offline_inspection_does_not_create_state_and_start_preserves_unrelated_files() {
    let f = Fixture::new();
    let dir = f.dir.join(".tho");
    assert_eq!(f.ok(&["list", "--json"]), "[]");
    assert!(f.ok(&["list"]).contains("tho run"));
    assert!(f.ok(&["daemon", "status"]).contains("stopped"));
    f.fail(&["daemon", "stop"], "not running");
    assert!(!dir.exists());
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    f.fail(&["daemon", "start"], "private");
    f.fail(&[&RUN[..], &["--json"]].concat(), "submission not sent");
    f.calls(0);
    assert!(!dir.join("daemon.sock").exists());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let file = dir.join("daemon.sock");
    fs::write(&file, "keep").unwrap();
    f.fail(&["daemon", "start"], "non-socket");
    assert_eq!(fs::read_to_string(file).unwrap(), "keep");
}

fn go_fixture() -> (Fixture, String) {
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
printf '%s\n' "$step" >> "$root/calls"
if [ "$step" = candidate ]; then
    exec 3<>"$root/gate"
    printf x >&3
    read -r release <&3
    exec 3>&-
fi
PATH=${PATH#*:}
export PATH
exec go "$@"
"#,
    )
    .unwrap();
    let path = format!("{}:{}", f.dir.display(), std::env::var("PATH").unwrap());
    (f, path)
}

#[test]
#[ignore = "explicit Go qualification with logging wrapper and portable replay"]
fn managed_go() {
    for (name, count, verdict) in [("ordered", 5, "passed"), ("sorted", 3, "rejected")] {
        let (f, path) = go_fixture();
        let execute = |args: &[&str]| success(f.cmd(args).env("PATH", &path).output().unwrap());
        let id = execute(&[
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
        f.calls(3);
        f.ok(&["pause", &id]);
        f.release();
        let settled = f.state(&id, if count == 5 { "paused" } else { "finished" });
        assert_eq!(settled["completed"].as_array().unwrap().len(), 3);
        f.calls(3);
        f.stop();
        f.calls(3);
        execute(&["resume", "--trust-local", &id]);
        // A restart discards the Go cache. Let the real observer wait under
        // the original run budget, beyond the fast fixture's 30-second wait.
        f.ok(&["attach", &id]);
        let end = f.status(&id);
        assert_eq!(end["state"], "finished");
        assert_eq!(end["result"], verdict);
        f.same(&format!("Go {name} before replay"), &before, &end, count);
        println!("{name} independently logged {:?}", &STEPS[..count]);
        f.stop();
        let portable = tempfile::tempdir().unwrap();
        fs::copy(BIN, portable.path().join("tho")).unwrap();
        copy_bundle(&f.dir.join("result"), portable.path(), name, count);
        let originals = f.dir.clone();
        drop(f);
        assert!(!originals.exists());
        replay_copy(portable.path(), name, verdict);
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

#[test]
fn empty_terminal_list_quit_and_selection_and_deliberate_detach() {
    let f = Fixture::new();
    let (mut master, mut empty) = terminal(&f, "");
    let hint = read_until(&mut master, "to quit");
    assert!(
        hint.contains("tho run") && !hint.contains("daemon"),
        "{hint}"
    );
    master.write_all(b"q\n").unwrap();
    wait(&mut empty);
    assert!(empty.wait().unwrap().success());
    assert!(!f.dir.join(".tho").exists());
    let (mut master, mut run) = terminal(&f, "run proposal.json --out result");
    let first = read_frame(&mut master);
    f.active();
    let id = f.list()[0]["run_id"].as_str().unwrap().to_owned();
    assert!(first.contains(&id));
    master.write_all(b"q\n").unwrap();
    let again = format!("tho attach {id}");
    read_until(&mut master, &again);
    wait(&mut run);
    assert!(run.wait().unwrap().success());
    let (mut master, mut list) = terminal(&f, "");
    let choices = read_until(&mut master, "to quit");
    assert!(choices.contains(&id));
    writeln!(master, "{id}").unwrap();
    assert!(read_frame(&mut master).contains("candidate"));
    kill_process(Pid::from_child(&list), Signal::INT).unwrap();
    read_until(&mut master, &again);
    wait(&mut list);
    assert!(list.wait().unwrap().success());
    f.calls(3);
    f.release();
    f.state(&id, "finished");
    f.stop();
    let done = f.ok(&["attach", &id]);
    assert!(
        done.contains("Passed") && done.contains("result") && done.contains("offline"),
        "{done}"
    );
    assert!(!f.dir.join(".tho/daemon.sock").exists());
    f.calls(5);
}

#[test]
fn interactive_run_reports_its_verdict_but_attach_only_inspects() {
    for (verdict, exit, calls) in [("Passed", 0, 5), ("Rejected", 0, 3), ("Unresolved", 1, 1)] {
        let f = Fixture::new();

        if verdict == "Rejected" {
            File::create(f.dir.join("reject")).unwrap();
        } else if verdict == "Unresolved" {
            fs::write(
                f.dir.join("evaluate.sh"),
                r#"echo version >> "$PATH/calls"
exit 7
"#,
            )
            .unwrap();
        }

        // Keep stderr separate from the PTY so diagnostics cannot pass as a view.
        let (mut master, slave) = terminal_pair();
        let mut run = f
            .cmd(&RUN[..4])
            .stdin(slave.try_clone().unwrap())
            .stdout(slave)
            .spawn()
            .unwrap();

        if calls > 1 {
            f.active();
            f.release();
        }

        let view = read_until(&mut master, "inspect the published bundle");
        assert!(view.contains(verdict), "{view}");
        wait(&mut run);
        let output = run.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let id = f.list()[0]["run_id"].as_str().unwrap().to_owned();

        if exit == 1 {
            let diagnostic = String::from_utf8(output.stderr).unwrap();
            assert!(diagnostic.contains("UNRESOLVED") && diagnostic.contains(&id));
        } else {
            assert!(output.stderr.is_empty());
        }

        assert_eq!(f.status(&id)["publication"], "published");
        assert_eq!(f.ok(&RUN), id);
        assert!(f.ok(&["attach", &id]).contains(verdict));
        f.calls(calls);
        f.stop();
    }
}

#[test]
fn scripts_and_foreground_never_create_an_owner() {
    for explicit in [false, true] {
        let f = Fixture::new();

        for args in [
            &[
                "run",
                "proposal.json",
                "--out",
                "result",
                "--detach",
                "--foreground",
            ][..],
            &["run", "proposal.json", "--out", "result", "--json"],
            &["resume", "run-0123456789abcdef0123456789abcdef"],
            &["attach", "bogus"],
            &[],
        ] {
            let o = f.cmd(args).output().unwrap();
            assert_eq!(o.status.code(), Some(2), "{o:?}");
            assert!(o.stdout.is_empty() && !o.stderr.is_empty());
        }

        f.ok(&["--help"]);
        f.ok(&["version"]);
        f.fail(&["status", "result"], "missing");
        let (mut terminal, mut child) = if explicit {
            let (m, c) = terminal(&f, "run proposal.json --out result --foreground");
            (Some(m), c)
        } else {
            (None, f.cmd(&RUN[..4]).stdin(Stdio::null()).spawn().unwrap())
        };
        f.active();
        assert!(!f.dir.join(".tho").exists());
        f.release();

        if let Some(master) = terminal.as_mut() {
            read_until(master, "PASSED");
        }

        wait(&mut child);
        assert!(child.wait().unwrap().success());
        assert_eq!(f.status("result")["result"], "passed");
        f.ok(&["resume", "--trust-local", "result"]);
        f.calls(5);
        let mut replay = f
            .cmd(&["replay", "--trust-local", "result"])
            .spawn()
            .unwrap();
        f.wait_for_candidate();
        f.release();
        wait(&mut replay);
        assert!(success(replay.wait_with_output().unwrap()).contains("REPLAY AGREES"));
        assert!(!f.dir.join(".tho").exists());
    }
}

#[test]
fn redirecting_either_stream_keeps_the_run_in_the_foreground() {
    for terminal_input in [true, false] {
        let f = Fixture::new();
        let (_master, tty) = terminal_pair();
        let mut command = f.cmd(&RUN[..4]);

        if terminal_input {
            command.stdin(tty);
        } else {
            command.stdin(Stdio::null()).stdout(tty);
        }

        let mut run = command.spawn().unwrap();
        f.active();
        assert!(!f.dir.join(".tho").exists());
        f.release();
        wait(&mut run);
        assert!(run.wait().unwrap().success());
        assert_eq!(f.status("result")["result"], "passed");
        f.calls(5);
        assert!(!f.dir.join(".tho").exists());
    }
}

#[test]
fn warm_and_cold_runs_use_the_submitting_shell_and_frozen_tools() {
    for warm in [false, true] {
        let f = Fixture::new();
        let other = Fixture::new();

        if warm {
            f.start();
        }

        let submit = |args: &[&str]| {
            let mut command = f.cmd(args);
            command.current_dir(&other.dir).env("PATH", &other.dir);
            command
        };
        let start = Instant::now();
        let id = success(submit(&RUN).output().unwrap());
        let latency = start.elapsed();
        other.active();
        let before = f.status(&id);
        assert_eq!(
            before["destination"],
            other.dir.join("result").to_str().unwrap()
        );
        f.calls(0);
        f.ok(&["pause", &id]);
        other.release();
        let paused = f.state(&id, "paused");
        f.fail(&["resume", "--trust-local", &id], "incompatible");
        other.calls(3);
        assert_eq!(
            f.status(&id)["deadline_unix_ms"],
            paused["deadline_unix_ms"]
        );
        success(submit(&["resume", "--trust-local", &id]).output().unwrap());
        let after = f.state(&id, "finished");
        other.same(if warm { "warm" } else { "cold" }, &before, &after, 5);
        f.calls(0);
        let bad = submit(&EXTRA).env("PATH", "relative").output().unwrap();
        assert_eq!(bad.status.code(), Some(1));
        assert!(bad.stdout.is_empty() && String::from_utf8_lossy(&bad.stderr).contains("PATH"));
        assert_eq!(f.list().len(), 1);
        assert!(!other.dir.join(".other.tho").exists());
        println!("warm={warm} submission latency {latency:?}");
        f.stop();
    }
}

#[test]
fn offline_pages_preserve_unavailable_entries_and_evidence() {
    let f = Fixture::new();
    let id = f.ok(&RUN);
    f.active();
    f.release();
    let live = f.state(&id, "finished");
    f.stop();
    let home = f.dir.join(".tho");
    let db = home.join("runs.sqlite3");
    let run = f.dir.join(".result.tho/run.sqlite3");
    let registry = rusqlite::Connection::open(&db).unwrap();
    let missing = "run-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    registry
        .execute(
            "INSERT INTO runs VALUES (?,?,1)",
            (missing, f.dir.join("missing").to_str().unwrap()),
        )
        .unwrap();
    drop(registry);
    let before = [&db, &run].map(|p| fs::read(p).unwrap());
    let list = f.list();
    assert_eq!(list[0]["run_id"], missing);
    assert!(list[0]["diagnostic"].is_string());
    assert_eq!(list[1]["service_health"], "offline");
    assert_eq!(list[1]["completed"], live["completed"]);
    let page: Value =
        serde_json::from_str(&f.ok(&["list", "--before", missing, "--limit", "1", "--json"]))
            .unwrap();
    assert_eq!(page[0], f.status(&id));
    assert_eq!(page[0]["result"], "passed");
    assert_eq!([&db, &run].map(|p| fs::read(p).unwrap()), before);
    fs::write(&db, "invalid").unwrap();
    f.fail(&["list", "--json"], "database");
    assert_eq!(fs::read(&db).unwrap(), b"invalid");
    assert!(!home.join("daemon.sock").exists());
}

fn copy_bundle(source: &Path, portable: &Path, name: &str, count: usize) {
    let copy = portable.join(name);
    fs::create_dir(&copy).unwrap();

    for file in fs::read_dir(source).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), copy.join(file.file_name())).unwrap();
    }

    let record: Value =
        serde_json::from_slice(&fs::read(copy.join("record.json")).unwrap()).unwrap();
    assert_eq!(record["version"], 1);
    assert_eq!(record["attempts"].as_array().unwrap().len(), count);
    println!("build {}", record["tho"]);
}

fn replay_copy(portable: &Path, name: &str, verdict: &str) {
    let message = success(
        Command::new(portable.join("tho"))
            .current_dir(portable)
            .env_clear()
            .env("HOME", portable)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .args(["replay", "--trust-local", name])
            .output()
            .unwrap(),
    );
    assert!(message.contains("REPLAY AGREES") && message.contains(&verdict.to_uppercase()));
    println!("{message}");
}

// Observe the independent gate and filesystem only during the unattended
// interval. Even a successful status request would shift the idle boundary.
#[test]
#[ignore = "real Go, controlling terminal loss and the production ten-minute idle interval"]
fn transparent_go() {
    use std::os::unix::fs::MetadataExt;
    let (f, path) = go_fixture();
    let portable = tempfile::tempdir().unwrap();
    fs::copy(BIN, portable.path().join("tho")).unwrap();
    let socket = f.dir.join(".tho/daemon.sock");
    let start = Instant::now();
    let (mut master, mut first) =
        terminal_with_path(&f, "run ordered.json --out ordered", path.as_ref());
    let frame = read_frame(&mut master);
    let latency = start.elapsed();
    let wait_gate = || {
        let end = Instant::now() + Duration::from_secs(300);
        let mut byte = [0];
        while !matches!((&f.gate).read(&mut byte), Ok(1) if byte[0]==b'x') {
            assert!(Instant::now() < end, "no candidate before deadline");
            thread::sleep(Duration::from_millis(100));
        }
    };
    wait_gate();
    let before = f.list().remove(0);
    let id = before["run_id"].as_str().unwrap();
    assert!(frame.contains(id) && frame.contains("Accepted"));
    assert_eq!(before["outstanding"]["step"], "candidate");
    drop(master);
    wait(&mut first);
    let mut observer = f
        .cmd(&["attach", id])
        .current_dir(f.dir.join("fresh"))
        .spawn()
        .unwrap();
    let view = read_frame(observer.stdout.as_mut().unwrap());
    assert!(view.contains(before["attempt_id"].as_str().unwrap()));
    observer.kill().unwrap();
    observer.wait().unwrap();
    let fresh = f.list().remove(0);
    assert_eq!(fresh["outstanding"], before["outstanding"]);
    assert_eq!(fresh["deadline_unix_ms"], before["deadline_unix_ms"]);
    f.calls(3);
    println!("release PTY cold acceptance and first view {latency:?}, {id}");
    f.release();
    let bundle = f.dir.join("ordered");
    let limit = Instant::now() + Duration::from_secs(300);

    while !bundle.join("record.sha256").is_file() {
        assert!(Instant::now() < limit);
        thread::sleep(Duration::from_millis(50));
    }

    let published = Instant::now();
    let identity = bundle.metadata().unwrap().ino();
    let bytes = fs::read(bundle.join("record.json")).unwrap();

    while socket.exists() {
        assert!(published.elapsed() < Duration::from_secs(660));
        thread::sleep(Duration::from_millis(100));
    }

    println!("publication to automatic exit {:?}", published.elapsed());
    assert!(published.elapsed() >= Duration::from_secs(599));
    let after = f.list().remove(0);
    assert_eq!(after["service_health"], "offline");
    assert_eq!(after["result"], "passed");
    assert_eq!(after["publication"], "published");
    f.same("real Go terminal loss and idle", &before, &after, 5);
    assert!(f.ok(&["attach", id]).contains("ordered"));
    assert_eq!(f.status(id), after);
    assert!(!socket.exists());
    fs::rename(f.dir.join("calls"), f.dir.join("ordered.calls")).unwrap();
    let receipt: Value = serde_json::from_str(&success(
        f.cmd(&[
            "run",
            "sorted.json",
            "--out",
            "sorted",
            "--detach",
            "--json",
        ])
        .env("PATH", &path)
        .output()
        .unwrap(),
    ))
    .unwrap();
    let sorted = receipt["run_id"].as_str().unwrap();
    assert_ne!(id, sorted);
    wait_gate();
    let checking = f.status(sorted);
    f.calls(3);
    f.release();
    let result = f.state(sorted, "finished");
    assert_eq!(result["result"], "rejected");
    assert_eq!(receipt["deadline_unix_ms"], result["deadline_unix_ms"]);
    f.same("real Go detached sorted", &checking, &result, 3);
    assert_eq!(f.list().len(), 2);
    assert_eq!(identity, bundle.metadata().unwrap().ino());
    assert_eq!(bytes, fs::read(bundle.join("record.json")).unwrap());
    f.stop();
    copy_bundle(&bundle, portable.path(), "ordered", 5);
    copy_bundle(&f.dir.join("sorted"), portable.path(), "sorted", 3);
    let originals = f.dir.clone();
    drop(f);
    assert!(!originals.exists());
    replay_copy(portable.path(), "ordered", "passed");
    replay_copy(portable.path(), "sorted", "rejected");
}

#[test]
fn unknown_socket_and_unresponsive_owner_are_preserved_with_bounded_waits() {
    use std::os::unix::{fs::MetadataExt, net::UnixListener};
    let f = Fixture::new();
    let dir = f.dir.join(".tho");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let socket = dir.join("daemon.sock");
    let unrelated = UnixListener::bind(&socket).unwrap();
    let ino = socket.symlink_metadata().unwrap().ino();
    f.fail(&RUN, "cannot verify");
    drop(unrelated);
    f.fail(&RUN, "cannot verify");
    assert_eq!(socket.symlink_metadata().unwrap().ino(), ino);
    fs::remove_file(&socket).unwrap();

    let mut owner = serve(&f);
    let pid = Pid::from_child(&owner);
    let original = f.ok(&["daemon", "status"]);
    kill_process(pid, Signal::STOP).unwrap();
    let start = Instant::now();
    let contenders: Vec<_> = [&RUN[..], &["daemon", "start"], &["list", "--json"]]
        .iter()
        .map(|args| f.cmd(args).spawn().unwrap())
        .collect();
    let replies: Vec<_> = contenders
        .into_iter()
        .map(|c| c.wait_with_output().unwrap())
        .collect();
    let elapsed = start.elapsed();
    kill_process(pid, Signal::CONT).unwrap();

    for reply in replies {
        assert_eq!(reply.status.code(), Some(1), "{reply:?}");
        assert!(
            reply.stdout.is_empty()
                && String::from_utf8_lossy(&reply.stderr).contains("10 seconds"),
            "{reply:?}"
        );
    }

    println!("unresponsive owner, three concurrent clients, 10s limit {elapsed:?}");
    assert!(elapsed < Duration::from_secs(13));
    assert_eq!(f.ok(&["daemon", "status"]), original);
    assert!(f.list().is_empty());
    f.calls(0);
    f.stop();
    assert!(owner.wait().unwrap().success());
}

// Use separately built binaries so this remains opt-in and hermetic tests
// never depend on Git, a particular checkout or an installed toolchain.
#[test]
#[ignore = "requires THO_ST1G pointing to the ST.1g binary"]
fn st1g_busy_owner_survives_protocol_change_in_both_directions() {
    let old = PathBuf::from(std::env::var_os("THO_ST1G").unwrap());
    assert!(old.is_absolute() && old.is_file());
    let current = Path::new(BIN);
    for (owner, client) in [(old.as_path(), current), (current, old.as_path())] {
        let f = Fixture::new();
        let run = |bin: &Path, args: &[&str]| f.cmd_with(bin, args).output().unwrap();
        let original = success(run(owner, &["daemon", "start"]));
        let id = success(run(owner, &RUN));
        f.active();
        let marker = f.dir.join(".tho/daemon.identity");
        let identity = fs::read(&marker).unwrap();

        for (args, reason) in [
            (&["status", &id, "--json"][..], "cannot verify"),
            (&RUN[..], "busy"),
            (&["daemon", "start"][..], "busy"),
        ] {
            let denied = run(client, args);
            assert_eq!(denied.status.code(), Some(1), "{denied:?}");
            assert!(
                String::from_utf8_lossy(&denied.stderr).contains(reason),
                "{denied:?}"
            );
            assert_eq!(fs::read(&marker).unwrap(), identity);
            f.calls(3);
        }

        f.release();
        until(|| {
            let status = success(run(owner, &["status", &id, "--json"]));
            serde_json::from_str::<Value>(&status).unwrap()["state"] == "finished"
        });
        assert_ne!(success(run(client, &["daemon", "start"])), original);
        assert_eq!(success(run(client, &RUN)), id);
        success(run(client, &["daemon", "stop"]));
        assert_eq!(f.list()[0]["run_id"], id);
        f.calls(5);
        println!(
            "{} preserved {id}, idle handover, five calls",
            success(run(owner, &["version"]))
        );
    }
}

#[test]
#[ignore = "requires THO_ST1B, THO_ST1C and THO_OTHER_BUILD absolute binary paths"]
fn cross_version() {
    let [b, c, other] = ["THO_ST1B", "THO_ST1C", "THO_OTHER_BUILD"].map(|key| {
        let exe = PathBuf::from(std::env::var_os(key).unwrap());
        assert!(exe.is_absolute() && exe.is_file());
        exe
    });
    let command = Fixture::cmd_with;
    let current = Path::new(BIN);

    for (producer, reader) in [
        (b.as_path(), current),
        (c.as_path(), current),
        (current, b.as_path()),
        (current, c.as_path()),
    ] {
        let f = Fixture::new();
        let run = command(&f, producer, &RUN[..4])
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        f.active();
        f.release();
        assert!(success(run.wait_with_output().unwrap()).contains("PASSED"));
        let status = |bin: &Path| {
            success(
                command(&f, bin, &["status", "result", "--json"])
                    .output()
                    .unwrap(),
            )
        };
        let view = status(producer);
        assert_eq!(view, status(reader));
        success(
            command(&f, reader, &["resume", "--trust-local", "result"])
                .output()
                .unwrap(),
        );
        f.calls(5);
        let replay = command(&f, reader, &["replay", "--trust-local", "result"])
            .spawn()
            .unwrap();
        f.wait_for_candidate();
        f.release();
        assert!(success(replay.wait_with_output().unwrap()).contains("REPLAY AGREES"));
        assert!(!f.dir.join(".tho").exists());
        let version = |bin: &Path| success(command(&f, bin, &["version"]).output().unwrap());
        println!(
            "{} -> {} matching foreground status, resume and replay",
            version(producer),
            version(reader)
        );
    }

    let f = Fixture::new();
    let old = |args: &[&str]| success(command(&f, &c, args).output().unwrap());
    old(&["daemon", "start"]);
    f.fail(&RUN, "cannot verify");
    f.calls(0);
    let id = old(&RUN);
    f.active();
    f.release();
    until(|| {
        let s: Value = serde_json::from_str(&old(&["status", &id, "--json"])).unwrap();
        s["state"] == "finished"
    });
    old(&["daemon", "stop"]);
    assert_eq!(f.list()[0]["run_id"], id);
    assert_eq!(f.ok(&RUN), id);
    f.calls(5);
    f.stop();
    println!("legacy owner preserved, same ID {id} after upgrade, five calls");

    let f = Fixture::new();
    let first = success(command(&f, &other, &["daemon", "start"]).output().unwrap());
    let id = f.ok(&RUN);
    f.active();
    let second = f.ok(&["daemon", "status"]);
    assert_ne!(first, second);
    let busy = command(&f, &other, &["daemon", "start"]).output().unwrap();
    assert_eq!(busy.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&busy.stderr).contains("busy"));
    // Selecting an ID immediately after a menu refresh must not require
    // retiring the very owner the menu is observing.
    let select = |active: bool| {
        let (mut master, slave) = terminal_pair();
        let mut menu = command(&f, &other, &[])
            .stdin(slave.try_clone().unwrap())
            .stdout(slave)
            .spawn()
            .unwrap();
        assert!(read_until(&mut master, "to quit").contains(&id));
        writeln!(master, "{id}").unwrap();

        if active {
            assert!(read_frame(&mut master).contains("candidate"));
            master.write_all(b"q\n").unwrap();
        } else {
            assert!(read_until(&mut master, "Passed").contains(&id));
        }

        wait(&mut menu);
        success(menu.wait_with_output().unwrap());
        assert_eq!(second, f.ok(&["daemon", "status"]));
    };
    select(true);
    f.calls(3);
    f.release();
    f.state(&id, "finished");
    select(false);
    f.stop();
    f.calls(5);
    println!("idle handoff {first} -> {second}, busy replacement refused for {id}");
}

#[test]
fn worker_foreground_waits_share_the_managed_slot_and_interrupt_cancels() {
    for explicit in [true, false] {
        let f = Fixture::new();
        let revision = "0123456789abcdef0123456789abcdef01234567";
        fs::write(
            f.dir.join("tho.toml"),
            "version=1\nname='test'\nsource='fresh'\n\
             [campaigns]\npropose='task.toml'\n[evaluators]\ndedup='checks.toml'",
        )
        .unwrap();
        fs::write(
            f.dir.join("task.toml"),
            format!(
                "version=1\nevaluator='dedup'\n[assignment]\n\
                     question='Preserve order?'\nrevision='{revision}'\noutput='candidate.go'"
            ),
        )
        .unwrap();
        fs::write(
            f.dir.join("checks.toml"),
            "version=1\ncontract='contract.json'",
        )
        .unwrap();
        fs::write(
            f.dir.join("operator.toml"),
            "version=1\nworker='scripted-ordered'",
        )
        .unwrap();
        let git = f.dir.join("git");
        fs::write(
            &git,
            format!(
                r#"#!/bin/sh
case "$5" in
    -t) printf 'commit\n' ;;
    -z) printf '100644 blob {revision}\toriginal\000' ;;
    blob) printf 'baseline\n' ;;
esac
"#
            ),
        )
        .unwrap();
        fs::set_permissions(git, fs::Permissions::from_mode(0o700)).unwrap();
        let mut run = f.cmd(&[
            "run",
            "propose",
            "--out",
            "result",
            "--environment",
            "operator.toml",
        ]);

        if explicit {
            run.arg("--foreground");
        }

        let mut client = run.spawn().unwrap();
        f.active();
        assert!(client.try_wait().unwrap().is_none());
        let snapshot = &f.list()[0];
        let id = snapshot["run_id"].as_str().unwrap();
        assert_eq!(snapshot["worker"]["runtime"], "scripted-ordered");
        assert_eq!(snapshot["worker"]["attempts"][0]["disposition"], "accepted");
        f.fail(
            &[
                "run",
                "propose",
                "--detach",
                "--out",
                "second",
                "--environment",
                "operator.toml",
            ],
            "busy",
        );

        if explicit {
            kill_process(Pid::from_child(&client), Signal::INT).unwrap();
            wait(&mut client);
            let out = client.wait_with_output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("cancelled"));
            assert_eq!(f.status(id)["cleanup"], "confirmed");
            f.calls(3);
        } else {
            f.release();
            let text = success(client.wait_with_output().unwrap());
            assert!(text.contains("scripted-ordered") && text.contains("Passed"));
            assert_eq!(f.status(id)["result"], "passed");
            f.calls(5);
        }

        f.stop();
    }
}
