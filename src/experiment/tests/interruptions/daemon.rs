//! Kill a separate service at precise boundaries in the production engine.
//! Only the library test executable has the checkpoint handshake.

use rustix::process::{Pid, Signal, kill_process};

use super::*;
use crate::experiment::definition::Selected;
use crate::experiment::service::owner_absent;

pub(super) mod desktop;
mod environment;
mod generated;
mod inspection;
mod investigation;
mod named;
mod planning;

const SUBMIT: &str = "tho run source/proposal.json --out result --detach";

fn fixture() -> Fixture {
    let f = Fixture::new();

    for tool in ["go", "mv"] {
        let p = f.root.path().join(tool);
        fs::write(&p, "unused").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
    }

    fs::write(
        f.root.path().join("source/evaluate.sh"),
        format!(
            r#"set -eu
step=version
if [ "$1" != version ]; then
    step=baseline
    impl=
    read -r impl < implementation || :
    if [ "$impl" = "package main" ]; then
        impl=optimized
        while read -r line; do
            case "$line" in *sort.Ints*) impl=sorted ;; esac
        done < implementation
    fi
    if [ "$impl" = optimized ] || [ "$impl" = sorted ]; then step=candidate; fi
    if [ "$1" = time ]; then step=$step-time; fi
fi
printf '%s\n' "$step" >> "$PATH/calls"
case "$1" in
    version) printf 'fixture v1\n' ;;
    check)
        if [ "$impl" = sorted ]; then printf '%s\n' '{}'
        else printf '%s\n' '{CORRECT}'; fi ;;
    time) printf '{{"nanoseconds":5}}\n' ;;
esac
"#,
            CORRECT.replace("[3,1,2]", "[1,2,3]")
        ),
    )
    .unwrap();
    f
}

/// Writes an executable double whose first launch is already behind it.
///
/// macOS checks a new executable when it first starts. Every check on the
/// machine waits for the same service, so on a busy one it takes seconds. A
/// run's budget or the Git reader's fixed limit would otherwise pay for that.
///
/// The check belongs to the file, not its content. Start an empty script, then
/// write the double over it, so the double itself never runs early. A test can
/// replace the content again in the same way, but a new file starts over.
pub(in crate::experiment) fn double(path: &Path, script: impl AsRef<[u8]>) {
    fs::write(path, "#!/bin/sh\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();

    if cfg!(target_os = "macos") {
        finish(&mut Command::new(path), "");
    }

    fs::write(path, script).unwrap();
}

// In the real check the wrapper records each tool call before delegating to
// the installed Go. It lives outside the files removed during the pause.
fn search_path(root: &Path, go: bool) -> String {
    if !go {
        return root.display().to_string();
    }

    let wrapper = root.join("go");
    fs::write(
        &wrapper,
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
PATH=${PATH#*:}
export PATH
exec go "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    format!("{}:{}", root.display(), std::env::var("PATH").unwrap())
}

fn copy_files(source: &Path, dest: &Path) {
    fs::create_dir(dest).unwrap();
    for file in fs::read_dir(source).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), dest.join(file.file_name())).unwrap();
    }
}

fn replay_pair(dest: &Path, go: bool, passing: &str, rejected: &str) {
    let mut path = search_path(dest, go);

    if go {
        // The logging wrapper delegates to the real toolchain. Keep both
        // provider CLIs and Git off the copied replay's search path.
        let tools = dest.join("tools");
        fs::create_dir(&tools).unwrap();

        for tool in ["go", "mv"] {
            let original = std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|dir| dir.join(tool))
                .find(|p| p.is_file())
                .unwrap();
            std::os::unix::fs::symlink(original, tools.join(tool)).unwrap();
        }

        path = format!("{}:{}", dest.display(), tools.display());
        fs::copy("target/release/tho", dest.join("tho")).unwrap();
    }

    let replay = |name: &str| {
        let mut cmd = if go {
            let mut cmd = Command::new(dest.join("tho"));
            cmd.env_clear()
                .current_dir(dest)
                .args(["replay", "--trust-local", name]);
            cmd
        } else {
            let mut cmd = command(dest, "cli");
            cmd.env("THO_TEST_ARGS", format!("tho replay --trust-local {name}"));
            cmd
        };
        cmd.env("HOME", dest).env("PATH", &path).output().unwrap()
    };

    for (name, verdict) in [(passing, "PASSED"), (rejected, "REJECTED")] {
        verification::check_views(&dest.join(name));
        let result = replay(name);
        assert!(result.status.success(), "{result:?}");
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(
            text.contains("REPLAY AGREES") && text.contains(verdict),
            "{text}"
        );
        println!("{name} {text}");
    }

    let calls = fs::read_to_string(dest.join("calls")).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), ALL[..3].repeat(2));
    fs::write(dest.join(passing).join("candidate"), "changed").unwrap();
    let refused = replay(passing);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("candidate checksum mismatch"));
    assert_eq!(fs::read_to_string(dest.join("calls")).unwrap(), calls);
    assert!(!dest.join("workers").exists() && !dest.join(".tho").exists());
    println!(
        "Replay added 3 + 3 correctness calls. Tampering added 0. Original project, writer and service state removed."
    );
}

impl Fixture {
    /// Writes the operator's default for clients whose HOME is this root.
    fn configure(&self, settings: &str) -> PathBuf {
        let home = self.root.path().join(".tho");
        fs::create_dir_all(&home).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(home.join("environment.toml"), settings).unwrap();
        home.join("environment.toml")
    }

    fn client(&self, args: &str) -> Command {
        let mut cmd = self.cmd("cli");
        cmd.env("HOME", self.root.path())
            .env("THO_TEST_WORKER_DIR", self.root.path())
            .env("PATH", self.root.path())
            .env("THO_TEST_ARGS", args);
        cmd
    }

    fn json(&self, args: &str) -> Value {
        let o = self.client(args).output().unwrap();
        assert!(o.status.success(), "{o:?}");
        serde_json::from_str(
            String::from_utf8(o.stdout)
                .unwrap()
                .lines()
                .find(|s| s.starts_with('[') || s.starts_with('{'))
                .unwrap(),
        )
        .unwrap()
    }

    fn wait_state(&self, id: &str, state: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let view = self.json(&format!("tho status {id} --json"));

            if view["state"] == state {
                return view;
            }

            assert!(
                Instant::now() < until,
                "expected {state}, got {}",
                view["state"]
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn submit_and_wait(&self, out: &str) {
        let receipt = self.json(&format!("{} --json", SUBMIT.replace("result", out)));
        let end = self.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
        assert_eq!(end["result"], "passed");
        assert_eq!(end["publication"], "published");
    }

    fn serve(&self, point: &str) -> Daemon {
        self.configured(point, &[])
    }

    fn configured(&self, point: &str, settings: &[(&str, &str)]) -> Daemon {
        // A status probe takes a shared lock while offline. Direct serve has
        // no parent retry loop, so let it acquire the lock before probing.
        // A crash can leave the previous owner's marker in place.
        let marker = self.root.path().join(".tho/daemon.identity");
        let previous = fs::read(&marker).ok();
        let child = self
            .client("tho daemon serve")
            .env("THO_TEST_POINT", point)
            .envs(settings.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut daemon = Daemon(child);
        let until = Instant::now() + Duration::from_secs(20);

        while fs::read(&marker).ok() == previous {
            let exit = daemon.0.try_wait().unwrap();
            assert!(
                exit.is_none() && Instant::now() < until,
                "daemon not ready: {exit:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let status = self.client("tho daemon status").output().unwrap();
        let ready = format!("daemon ready (pid {})", daemon.0.id());
        assert!(
            String::from_utf8_lossy(&status.stdout).contains(&ready),
            "{status:?}"
        );
        daemon
    }
}

struct Daemon(Child);

impl Daemon {
    fn checkpoint(&mut self, point: &str) {
        announced(&mut self.0, point);
    }

    /// Whether an announcement is waiting, or arrives while time is left.
    fn announces_within(&self, left: Duration) -> bool {
        let pipe = self.0.stderr.as_ref().unwrap();
        let ready = poll(
            &mut [PollFd::new(pipe, PollFlags::IN)],
            Some(&left.try_into().unwrap()),
        );
        ready.unwrap() > 0
    }

    fn exited(&mut self) {
        let exit = self.exit_status();
        assert!(exit.success(), "{exit:?}");
    }

    fn exit_status(&mut self) -> std::process::ExitStatus {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(exit) = self.0.try_wait().unwrap() {
                return exit;
            }

            assert!(Instant::now() < until, "child failed to exit");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn release(&mut self) {
        self.0.stdin.as_mut().unwrap().write_all(b"x").unwrap();
    }

    fn crash(&mut self) {
        crash(&mut self.0);
    }

    fn stop(&mut self, f: &Fixture) {
        finish(&mut f.client("tho daemon stop"), "");
        assert!(self.0.wait().unwrap().success());
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            // Hold the input until the daemon is gone, as `crash` does.
            let _input = self.0.stdin.take();
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// Stops the daemon that a test's own client started, even when an assertion
/// fails first. Left alone, it would outlive the test by its idle limit.
struct Successor<'a>(&'a Fixture);

impl Drop for Successor<'_> {
    fn drop(&mut self) {
        // Only a held home has a daemon to ask.
        if !matches!(owner_absent(&self.0.root.path().join(".tho")), Ok(false)) {
            return;
        }

        let status = self.0.client("tho daemon status").output();
        let pid = status.as_ref().ok().and_then(|status| {
            String::from_utf8_lossy(&status.stdout)
                .split_once("daemon ready (pid ")
                .and_then(|(_, rest)| rest.split_once(')')?.0.parse().ok())
                .and_then(Pid::from_raw)
        });

        // A daemon with a run in progress refuses to stop, so kill it.
        match pid {
            Some(pid) => {
                let _ = kill_process(pid, Signal::KILL);
            }
            None => eprintln!("a daemon may still be running: {status:?}"),
        }
    }
}

#[test]
fn losing_the_freeze_to_a_foreground_run_releases_the_reservation() {
    let f = fixture();
    let mut service = f.serve("install");
    let detached = f
        .client(SUBMIT)
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    service.checkpoint("install");
    finish(
        &mut f.client("tho run source/proposal.json --out result"),
        "",
    );
    let winner = f.snapshot();
    assert_eq!(winner["result"], "passed");
    service.release();
    let lost = detached.wait_with_output().unwrap();
    assert_eq!(lost.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&lost.stderr).contains("cannot create"));
    assert_eq!(f.json("tho list --json"), json!([]));
    f.calls(&ALL);

    // Let the next install pass through the same checkpoint.
    service.release();
    f.submit_and_wait("second");
    service.stop(&f);
    let mut restarted = f.serve("");
    f.submit_and_wait("third");
    assert_eq!(f.json("tho list --json").as_array().unwrap().len(), 2);
    assert_eq!(f.snapshot(), winner);
    f.calls(&ALL.repeat(3));
    restarted.stop(&f);
}

fn fail_reopen(f: &Fixture, service: &mut Daemon) -> (Value, PathBuf) {
    let mut detached = f
        .client(SUBMIT)
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    service.checkpoint("installed");
    let before = f.snapshot();
    let saved = f.root.path().join("saved");
    fs::rename(f.database(), &saved).unwrap();
    service.release();
    assert_eq!(detached.wait().unwrap().code(), Some(1));
    let found = f.json("tho list --json");
    assert_eq!(found[0]["run_id"], before["run_id"]);
    assert!(found[0]["diagnostic"].is_string());
    finish(&mut f.client(&SUBMIT.replace("result", "other")), "busy");
    (before, saved)
}

#[test]
fn failure_reopening_an_installed_run_preserves_its_identity() {
    let f = fixture();
    let mut service = f.serve("installed");
    let (before, saved) = fail_reopen(&f, &mut service);
    service.stop(&f);
    fs::rename(saved, f.database()).unwrap();
    let mut restarted = f.serve("");
    let run = &f.json("tho list --json")[0];
    assert_eq!(run["run_id"], before["run_id"]);
    assert_eq!(run["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(run["state"], "interrupted");
    f.calls(&[]);
    let id = run["run_id"].as_str().unwrap();
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    assert_eq!(f.wait_state(id, "finished")["result"], "passed");
    f.calls(&ALL);
    restarted.stop(&f);
}

#[test]
fn restored_run_must_confirm_before_control_or_dispatch() {
    let f = fixture();
    let mut service = f.serve("installed,intent");
    let (before, saved) = fail_reopen(&f, &mut service);
    let id = before["run_id"].as_str().unwrap();
    fs::rename(&saved, f.database()).unwrap();
    let registry = Connection::open(f.root.path().join(".tho/runs.sqlite3")).unwrap();
    let provisional = || {
        registry
            .query_row("SELECT provisional FROM runs WHERE id=?", [id], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap()
    };
    registry
        .execute_batch(
            "CREATE TRIGGER refuse_confirmation BEFORE UPDATE OF provisional ON runs
             BEGIN SELECT RAISE(ABORT, 'confirmation failed'); END;",
        )
        .unwrap();
    let resume = format!("tho resume --trust-local {id}");

    for cmd in [
        &resume,
        &format!("tho pause {id}"),
        &format!("tho cancel {id}"),
    ] {
        finish(&mut f.client(cmd), "confirmation failed");
        let view = f.json(&format!("tho status {id} --json"));
        assert_eq!(view["state"], "interrupted");
        assert_eq!(view["deadline_unix_ms"], before["deadline_unix_ms"]);
        assert!(provisional());
        f.calls(&[]);
    }

    registry
        .execute_batch("DROP TRIGGER refuse_confirmation")
        .unwrap();
    finish(&mut f.client(&resume), "");
    service.checkpoint("intent");
    assert!(!provisional());
    service.crash();
    let pending = f.snapshot();
    assert_eq!(pending["run_id"], id);
    assert_eq!(pending["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(pending["outstanding"]["step"], "version");

    // The successor cannot know whether the first attempt actually spawned.
    let dir = f.root.path().join(".result.tho");
    fs::rename(&dir, &saved).unwrap();
    let mut restarted = f.serve("");
    let found = f.json("tho list --json");
    assert_eq!(found[0]["run_id"], id);
    assert!(found[0]["diagnostic"].is_string());
    finish(&mut f.client(&SUBMIT.replace("result", "other")), "busy");
    fs::rename(&saved, &dir).unwrap();
    let blocked = f.json(&format!("tho status {id} --json"));
    assert_eq!(blocked["outstanding"], pending["outstanding"]);
    assert_eq!(blocked["cleanup"], "unconfirmed");
    finish(&mut f.client(&resume), "completion unknown");
    f.calls(&[]);
    restarted.stop(&f);
}

#[test]
fn cancellation_during_pause_cleanup_publishes_and_releases_the_slot() {
    let f = fixture();
    let mut service = f.serve("candidate,paused");
    let receipt = f.json(&format!("{SUBMIT} --json"));
    let id = receipt["run_id"].as_str().unwrap();
    service.checkpoint("candidate");
    finish(&mut f.client(&format!("tho pause {id}")), "");
    service.release();
    service.checkpoint("paused");
    let before = f.snapshot();
    finish(&mut f.client(&format!("tho cancel {id}")), "");
    service.release();

    let end = f.wait_state(id, "cancelled");
    assert_eq!(end["completed"], before["completed"]);
    assert_eq!(end["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(end["cancel_requested"], true);
    assert_eq!(end["cleanup"], "confirmed");
    assert_eq!(end["result"], "unresolved");
    assert_eq!(end["publication"], "published");
    assert_eq!(f.record()["verdict"], "unresolved");
    f.calls(&ALL[..3]);
    // The next candidate needs no pause or cancellation.
    service.release();
    f.submit_and_wait("second");
    f.calls(&[&ALL[..3], &ALL].concat());
    service.stop(&f);
}

#[test]
fn crash_before_and_after_freeze_between_steps_and_after_rename() {
    for (point, count) in [
        ("reserved", 0),
        ("frozen", 0),
        ("candidate", 3),
        ("candidate-time", 5),
        ("prepared", 5),
        ("rename", 5),
    ] {
        let f = fixture();
        // Attaching below starts a daemon that no handle here owns.
        let _successor = Successor(&f);
        let mut service = f.serve(point);
        let mut submit = f
            .client(SUBMIT)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        service.checkpoint(point);
        service.crash();
        let _ = submit.wait().unwrap();
        f.calls(&ALL[..count]);

        if point == "reserved" {
            assert!(!f.database().exists());
            let mut restarted = f.serve("");
            assert_eq!(f.json("tho list --json"), json!([]));
            restarted.stop(&f);
            continue;
        }

        let before = f.snapshot();
        let id = before["run_id"].as_str().unwrap();

        if point == "rename" {
            assert_eq!(before["publication"], "unacknowledged");
        }

        let db = f.root.path().join(".tho/runs.sqlite3");
        let journal = f.database();
        let original = [&db, &journal].map(|path| fs::read(path).unwrap());
        let recorded = f.json(&format!("tho status {id} --json"));
        assert_eq!(recorded["service_health"], "offline");
        assert_eq!(recorded["publication"], before["publication"]);
        assert_eq!(recorded["completed"], before["completed"]);
        assert_eq!(f.json("tho list --json")[0]["run_id"], id);
        assert_eq!(
            original,
            [&db, &journal].map(|path| fs::read(path).unwrap())
        );
        let published = (point == "rename")
            .then(|| fs::read(f.root.path().join("result/record.json")).unwrap());
        finish(&mut f.client(&format!("tho attach {id}")), "");

        if let Some(bytes) = published {
            assert_eq!(
                bytes,
                fs::read(f.root.path().join("result/record.json")).unwrap()
            );
        }

        f.calls(&ALL[..count]);
        let found = f.json("tho list --json");
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["run_id"], id);
        assert_eq!(found[0]["deadline_unix_ms"], before["deadline_unix_ms"]);

        if count == 5 {
            assert_eq!(found[0]["publication"], "published");
        } else {
            assert_eq!(found[0]["state"], "interrupted");
        }

        let inspect = format!("tho status {id} --json");

        for _ in 0..2 {
            assert_eq!(f.json(&inspect)["completed"], before["completed"]);
            finish(&mut f.client(SUBMIT), "");
            f.calls(&ALL[..count]);
        }

        fs::remove_dir_all(f.root.path().join("source")).unwrap();
        let resume = format!("tho resume --trust-local {id}");
        finish(&mut f.client(&resume), "");
        let until = Instant::now() + Duration::from_secs(20);

        while f.json(&inspect)["publication"] != "published" {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(10));
        }

        finish(&mut f.client(&resume), "");
        let end = f.json(&inspect);
        f.calls(&ALL[..5]);
        assert_eq!(end["result"], "passed");
        assert_eq!(end["run_id"], id);
        assert_eq!(end["deadline_unix_ms"], before["deadline_unix_ms"]);
        assert_eq!(
            &end["completed"].as_array().unwrap()[..count],
            before["completed"].as_array().unwrap()
        );
        println!(
            "daemon SIGKILL at {point}: {id} -> {}, deadline {} -> {}, calls {count} -> 5, {} -> {}",
            end["run_id"],
            before["deadline_unix_ms"],
            end["deadline_unix_ms"],
            before["publication"],
            end["publication"]
        );
        println!(
            "checkpoint {point} committed attempt IDs {:?}",
            end["completed"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| &c["id"])
                .collect::<Vec<_>>()
        );
        finish(&mut f.client("tho daemon stop"), "");
    }
}

#[test]
fn crash_with_a_durable_intent_before_spawn_never_grants_a_retry() {
    let f = fixture();
    let mut service = f.serve("intent");
    finish(&mut f.client(SUBMIT), "");
    service.checkpoint("intent");
    service.crash();
    let before = f.snapshot();
    let id = before["run_id"].as_str().unwrap();
    assert_eq!(before["outstanding"]["step"], "version");
    f.calls(&[]);

    // Only this test knows that the OS never saw the spawn. A new owner
    // must treat the intent exactly like a lost, possibly live attempt.
    for _ in 0..2 {
        let mut restarted = f.serve("");
        let found = f.json("tho list --json");
        assert_eq!(found[0]["state"], "blocked");
        assert_eq!(found[0]["cleanup"], "unconfirmed");
        assert_eq!(found[0]["outstanding"], before["outstanding"]);
        assert_eq!(found[0]["run_id"], id);
        assert_eq!(found[0]["deadline_unix_ms"], before["deadline_unix_ms"]);
        finish(&mut f.client(SUBMIT), "");
        finish(
            &mut f.client(&format!("tho resume --trust-local {id}")),
            "completion unknown",
        );
        finish(&mut f.client(&SUBMIT.replace("result", "other")), "busy");
        restarted.stop(&f);
        f.calls(&[]);
    }

    let end = f.snapshot();
    println!(
        "daemon SIGKILL before spawn: {id} -> {}, outstanding {} -> {}, deadline {} -> {}, calls 0 -> 0, blocked",
        end["run_id"],
        before["outstanding"]["id"],
        end["outstanding"]["id"],
        before["deadline_unix_ms"],
        end["deadline_unix_ms"],
    );
}

#[test]
fn lose_the_client_between_acceptance_and_reply() {
    let f = fixture();
    let mut service = f.serve("accepted");
    let client = f
        .client(SUBMIT)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    service.checkpoint("accepted");
    kill(client);
    // The worker is still committing observations while the reply is held.
    let before = f.json("tho status result --json");
    service.release();
    let found = f.json("tho list --json");
    assert_eq!(found[0]["run_id"], before["run_id"]);
    let receipt = f.json(&format!("{SUBMIT} --json"));
    assert_eq!(receipt["run_id"], before["run_id"]);
    assert_eq!(receipt["deadline_unix_ms"], before["deadline_unix_ms"]);
    let until = Instant::now() + Duration::from_secs(20);

    while f.json("tho list --json")[0]["publication"] != "published" {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }

    f.calls(&ALL[..5]);
    println!(
        "killed client before reply: {} -> {}, deadline {} -> {}, 5 invocations",
        before["run_id"],
        receipt["run_id"],
        before["deadline_unix_ms"],
        receipt["deadline_unix_ms"]
    );
    service.stop(&f);
}

#[test]
fn expiry_while_offline_closes_the_paused_prefix() {
    let f = fixture();
    let mut service = f.serve("candidate");
    finish(&mut f.client(SUBMIT), "");
    service.checkpoint("candidate");
    service.crash();
    let id = f.snapshot()["run_id"].as_str().unwrap().to_owned();
    let mut restarted = f.serve("");
    finish(&mut f.client(&format!("tho pause {id}")), "");
    restarted.stop(&f);
    f.expire();
    let mut restarted = f.serve("");
    let end = f.json("tho list --json");
    assert_eq!(end[0]["result"], "unresolved");
    assert_eq!(end[0]["state"], "expired");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "timeout",
    );
    f.calls(&ALL[..3]);
    restarted.stop(&f);
}

const SHORT_IDLE: (&str, &str) = ("THO_TEST_IDLE_MS", "1800");

fn beyond_idle(daemon: &mut Daemon) {
    std::thread::sleep(Duration::from_millis(2200));
    assert!(daemon.0.try_wait().unwrap().is_none());
}

#[test]
fn idle_waits_for_dispatch_evaluation_and_cleanup_but_not_health_or_partial_requests() {
    let f = fixture();
    let mut daemon = f.configured("dispatch,candidate,cleanup", &[SHORT_IDLE]);
    let submit = f
        .client(&format!("{SUBMIT} --json"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    daemon.checkpoint("dispatch");
    beyond_idle(&mut daemon);
    f.calls(&[]);
    daemon.release();
    assert!(submit.wait_with_output().unwrap().status.success());
    daemon.checkpoint("candidate");
    beyond_idle(&mut daemon);
    f.calls(&ALL[..3]);
    daemon.release();
    daemon.checkpoint("cleanup");
    let run = &f.json("tho list --json")[0];
    assert_eq!(run["state"], "settling");
    assert_eq!(run["publication"], "published");
    f.calls(&ALL);
    beyond_idle(&mut daemon);
    let mut partial =
        std::os::unix::net::UnixStream::connect(f.root.path().join(".tho/daemon.sock")).unwrap();
    partial.write_all(b"{").unwrap();
    let start = Instant::now();
    daemon.release();

    while daemon.0.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(12));
        finish(&mut f.client("tho daemon status"), "");
        std::thread::sleep(Duration::from_millis(100));
    }

    daemon.exited();
    assert!(start.elapsed() >= Duration::from_millis(1800));
    println!(
        "idle after worker exit {:?} (1800 ms policy), {}",
        start.elapsed(),
        run["run_id"]
    );
    let after = &f.json("tho list --json")[0];
    assert_eq!(after["service_health"], "offline");
    assert_eq!(after["state"], "finished");
    assert_eq!(after["completed"], run["completed"]);
}

#[test]
fn idle_observer_grace_ends_after_the_last_watch_request() {
    use serde_json::json;

    let f = fixture();
    let mut daemon = f.configured("", &[SHORT_IDLE]);
    let ready = exchange(&f, json!({"instance": "", "request": "hello"}));

    // A protocol 22 watch renews a lease without a persistent connection.
    let refresh = || {
        let response = exchange(
            &f,
            json!({
                "instance": ready["Ready"]["instance"],
                "request": {"list": {"limit": 5, "before": null, "watch": true}}
            }),
        );
        assert_eq!(response["List"]["entries"], json!([]));
    };

    for _ in 0..2 {
        refresh();
        beyond_idle(&mut daemon);
    }

    let start = Instant::now();
    refresh();
    daemon.exited();
    // The final grace period (1500 ms) precedes the configured idle timeout.
    assert!(start.elapsed() >= Duration::from_millis(3300));
    f.calls(&[]);
}

#[test]
fn idle_observer_disappears_without_sending_a_goodbye() {
    let f = fixture();
    let mut daemon = f.configured("", &[SHORT_IDLE]);
    let mut observer = f.client("tho").stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(observer.stdout.take().unwrap()).lines();
    assert!(lines.any(|line| line.unwrap().contains("to quit")));
    beyond_idle(&mut daemon);
    beyond_idle(&mut daemon);
    assert!(observer.try_wait().unwrap().is_none());
    kill(observer);
    let start = Instant::now();
    daemon.exited();
    assert!(start.elapsed() >= Duration::from_millis(1800));
    println!(
        "idle after last observer SIGKILL {:?} including polling grace",
        start.elapsed()
    );
}

#[test]
fn a_sleeping_pause_still_holds_the_slot_until_expiry() {
    let f = fixture();
    let mut daemon = f.configured("candidate", &[SHORT_IDLE]);
    let receipt = f.json(&format!("{SUBMIT} --json"));
    let id = receipt["run_id"].as_str().unwrap();
    daemon.checkpoint("candidate");
    finish(&mut f.client(&format!("tho pause {id}")), "");
    daemon.release();
    let paused = f.wait_state(id, "paused");
    daemon.exited();
    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["state"], "paused");
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(offline["completed"], paused["completed"]);
    let home = f.root.path().join(".tho");

    // Discovery sees the same hold offline and through the socket. It
    // does not wake the daemon, change the pause or spend a grant.
    let blocked = || {
        let reason =
            crate::experiment::service::qualification_ready(&home, "no report").unwrap_err();
        assert!(reason.contains("tho list"), "{reason}");
    };

    blocked();
    assert!(owner_absent(&home).unwrap());
    finish(&mut f.client(&SUBMIT.replace("result", "other")), "busy");
    assert!(!owner_absent(&home).unwrap());
    blocked();
    assert_eq!(
        f.json(&format!("tho status {id} --json"))["state"],
        "paused"
    );
    finish(&mut f.client("tho daemon stop"), "");
    f.expire();
    finish(&mut f.client(&format!("tho attach {id}")), "");
    let expired = f.wait_state(id, "expired");
    assert_eq!(expired["result"], "unresolved");
    assert_eq!(expired["completed"], paused["completed"]);
    f.calls(&ALL[..3]);
    finish(&mut f.client("tho daemon stop"), "");
}

#[test]
fn lost_reply_reconnects_without_repeating_the_run() {
    let f = fixture();
    let mut daemon = f.configured("", &[("THO_TEST_LOSE_REPLY", "1")]);
    let receipt = f.json(&format!("{SUBMIT} --json"));
    let id = receipt["run_id"].as_str().unwrap();
    let end = f.wait_state(id, "finished");
    assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(f.json(&format!("{SUBMIT} --json")), receipt);
    assert_eq!(f.json("tho list --json").as_array().unwrap().len(), 1);
    f.calls(&ALL);
    println!("dropped acceptance reply: {receipt}, 5 calls");
    daemon.stop(&f);
}

#[test]
fn idle_retirement_and_admission_converge_on_one_successor() {
    let f = fixture();
    let mut old = f.configured("idle-exit", &[SHORT_IDLE]);
    old.checkpoint("idle-exit");
    let clients: Vec<_> = (0..3)
        .map(|_| {
            f.client(&format!("{SUBMIT} --json"))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    // The retiring owner has made its decision while clients are negotiating.
    std::thread::sleep(Duration::from_millis(500));
    old.release();
    old.exited();
    let receipt = f.json(&format!("{SUBMIT} --json"));

    for child in clients {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains(&receipt.to_string()));
    }

    let id = receipt["run_id"].as_str().unwrap();
    let end = f.wait_state(id, "finished");
    assert_eq!(receipt["deadline_unix_ms"], end["deadline_unix_ms"]);
    f.calls(&ALL);
    assert_eq!(f.json("tho list --json").as_array().unwrap().len(), 1);
    println!("idle-boundary clients: {receipt}, 5 calls");
    finish(&mut f.client("tho daemon stop"), "");
}

fn advertised_protocol(f: &Fixture) -> u64 {
    let reply = exchange(f, serde_json::json!({"instance": "", "request": "hello"}));
    reply["Ready"]["protocol"].as_u64().unwrap()
}

fn exchange(f: &Fixture, message: serde_json::Value) -> serde_json::Value {
    let mut socket =
        std::os::unix::net::UnixStream::connect(f.root.path().join(".tho/daemon.sock")).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    writeln!(socket, "{message}").unwrap();
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn incompatible_clients_only_replace_an_idle_verified_owner() {
    let f = fixture();
    let mut owner = f.serve("candidate");
    assert_eq!(advertised_protocol(&f), 22);
    let receipt = f.json(&format!("{SUBMIT} --json"));
    let different = || {
        let mut c = f.client("tho daemon start");
        c.env("THO_TEST_OLD_PROTOCOL", "1");
        c
    };
    owner.checkpoint("candidate");
    finish(&mut different(), "busy");
    let id = receipt["run_id"].as_str().unwrap();
    finish(
        f.client(&format!("tho attach {id}"))
            .env("THO_TEST_OLD_PROTOCOL", "1"),
        "busy",
    );

    // Inspection never replaces the owner. A client that may not decode its
    // replies must get the compatibility error, not a malformed response.
    for inspect in [
        "tho list --json".to_owned(),
        format!("tho status {id} --json"),
    ] {
        finish(
            f.client(&inspect).env("THO_TEST_OLD_PROTOCOL", "1"),
            "cannot verify the existing owner",
        );
    }

    assert!(owner.0.try_wait().unwrap().is_none());
    f.calls(&ALL[..3]);
    owner.release();
    let end = f.wait_state(id, "finished");
    finish(&mut different(), "");
    owner.exited();
    assert_eq!(advertised_protocol(&f), 21);
    // A submission from the original client takes the owner back through the
    // same cooperative handoff. The already accepted work stays untouched.
    assert_eq!(f.json(&format!("{SUBMIT} --json")), receipt);
    assert_eq!(advertised_protocol(&f), 22);
    assert_eq!(f.json(&format!("tho status {id} --json")), end);
    f.calls(&ALL);
    finish(&mut f.client("tho daemon stop"), "");
}

#[test]
fn successor_between_marker_read_and_negotiation() {
    let f = fixture();
    let mut old = f.serve("");
    let mut client = pause_with_stdout(
        &mut f.client("tho list --json"),
        "negotiating",
        Stdio::piped(),
    );
    old.crash();
    let mut current = f.serve("");
    client.stdin.take().unwrap().write_all(b"x").unwrap();
    let output = client.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line == "[]")
    );
    current.stop(&f);
}

#[test]
fn death_after_acceptance_recovers_the_receipt_without_dispatch() {
    let f = fixture();
    let mut owner = f.serve("accepted");
    let child = f
        .client(&format!("{SUBMIT} --json"))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    owner.checkpoint("accepted");
    let until = Instant::now() + Duration::from_secs(5);
    let before = loop {
        let view = f.json("tho status result --json");

        if view["publication"] == "published" {
            break view;
        }

        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    };
    owner.crash();
    let reply = child.wait_with_output().unwrap();
    assert!(reply.status.success(), "{reply:?}");
    let receipt = status_json(reply);
    assert_eq!(receipt["run_id"], before["run_id"]);
    assert_eq!(receipt["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(receipt["accepted"], true);
    assert_eq!(f.json("tho list --json")[0]["state"], "finished");
    f.calls(&ALL);
    println!("owner died before reply: {receipt}, 5 calls");
}

#[test]
fn offline_history_reads_a_hot_index_without_repairing_it() {
    let f = fixture();
    let mut owner = f.serve("");
    f.submit_and_wait("result");
    owner.stop(&f);
    let before = f.json("tho list --json");
    let id = before[0]["run_id"].as_str().unwrap();
    kill(pause(&mut f.cmd("index-transaction"), "transaction"));
    let root = f.root.path().join(".tho");
    let files = ["runs.sqlite3", "runs.sqlite3-journal"];
    let bytes = files.map(|file| fs::read(root.join(file)).unwrap());
    assert_eq!(before, f.json("tho list --json"));
    assert_eq!(before[0], f.json(&format!("tho status {id} --json")));
    assert_eq!(bytes, files.map(|file| fs::read(root.join(file)).unwrap()));
    assert!(!root.join("daemon.sock").exists());
    f.calls(&ALL);
}
