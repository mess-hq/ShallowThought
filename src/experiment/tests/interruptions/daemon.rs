//! Kill a separate service at precise boundaries in the production engine.
//! Only the library test executable has the checkpoint handshake.

use super::*;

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
    if [ "$impl" = optimized ]; then step=candidate; fi
    if [ "$1" = time ]; then step=$step-time; fi
fi
printf '%s\n' "$step" >> "$PATH/calls"
case "$1" in
    version) printf 'fixture v1\n' ;;
    check) printf '%s\n' '{CORRECT}' ;;
    time) printf '{{"nanoseconds":5}}\n' ;;
esac
"#
        ),
    )
    .unwrap();
    f
}

impl Fixture {
    fn client(&self, args: &str) -> Command {
        let mut cmd = self.cmd("cli");
        cmd.env("HOME", self.root.path())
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
            assert!(Instant::now() < until, "expected {state}, got {view}");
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
        let mut child = self
            .client("tho daemon serve")
            .env("THO_TEST_POINT", point)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while !self
            .client("tho list --json")
            .output()
            .unwrap()
            .status
            .success()
        {
            assert!(
                child.try_wait().unwrap().is_none() && Instant::now() < until,
                "daemon not ready"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        Daemon(child)
    }
}

struct Daemon(Child);

impl Daemon {
    fn checkpoint(&mut self, point: &str) {
        let mut line = String::new();
        BufReader::new(self.0.stderr.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), format!("ready {point}"));
    }
    fn release(&mut self) {
        self.0.stdin.as_mut().unwrap().write_all(b"x").unwrap();
    }
    fn crash(&mut self) {
        self.0.kill().unwrap();
        assert_eq!(self.0.wait().unwrap().signal(), Some(9));
    }
    fn stop(&mut self, f: &Fixture) {
        finish(&mut f.client("tho daemon stop"), "");
        assert!(self.0.wait().unwrap().success());
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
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
        let mut restarted = f.serve("");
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
        restarted.stop(&f);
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
