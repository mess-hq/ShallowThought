//! Drive the actual service, scripted child, supervisor, journal and assessor.
//! Only the Git reader and evaluator are fixtures in ordinary tests.

use super::*;

mod failures;
mod live;

const SUBMIT: &str = "tho run propose --project draft/tho.toml --environment ordered.toml --out result --detach --json";
const PIN: &str = "0123456789abcdef0123456789abcdef01234567";

fn project() -> Fixture {
    let f = fixture();
    let root = f.root.path();
    let draft = root.join("draft");
    fs::create_dir(&draft).unwrap();
    fs::create_dir(root.join("checkout")).unwrap();
    fs::write(
        draft.join("tho.toml"),
        r#"version = 1
name = "dedup"
source = "../checkout"
[campaigns]
propose = "propose.toml"
[evaluators]
dedup = "dedup.toml"
"#,
    )
    .unwrap();
    fs::write(
        draft.join("propose.toml"),
        format!(
            r#"version = 1
evaluator = "dedup"
budget_seconds = 240
[assignment]
question = "Does a set preserve order?"
revision = "{PIN}"
output = "candidate.go"
"#
        ),
    )
    .unwrap();
    fs::write(
        draft.join("dedup.toml"),
        "version = 1\ncontract = '../source/contract.json'",
    )
    .unwrap();

    for mode in ["ordered", "sorted"] {
        fs::write(
            root.join(format!("{mode}.toml")),
            format!("version = 1\nworker = 'scripted-{mode}'"),
        )
        .unwrap();
    }

    // The working file disagrees with the commit, and no candidate exists.
    fs::write(root.join("checkout/reference"), "local edits").unwrap();
    let git = root.join("git");
    fs::write(
        &git,
        format!(
            r#"#!/bin/sh
set -eu
case "$4:$5" in
    cat-file:-t) [ "$6" = "{PIN}" ]; printf 'commit\n' ;;
    ls-tree:-z) [ "$8" = reference ]; printf '100644 blob {PIN}\treference\000' ;;
    cat-file:blob) printf 'original' ;;
    *) exit 1 ;;
esac
"#
        ),
    )
    .unwrap();
    fs::set_permissions(git, fs::Permissions::from_mode(0o700)).unwrap();
    f
}

fn read_log(f: &Fixture, name: &str) -> Vec<String> {
    fs::read_to_string(f.root.path().join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn mode(f: &Fixture, fault: &str) {
    fs::write(f.root.path().join("mode"), fault).unwrap();
}

fn wait_for(f: &Fixture, name: &str) {
    let end = Instant::now() + Duration::from_secs(15);
    while !f.root.path().join(name).exists() {
        assert!(
            Instant::now() < end,
            "missing {name}, history {}",
            f.json("tho list --json")
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn finished(f: &Fixture, receipt: &Value) -> Value {
    let id = receipt["run_id"].as_str().unwrap();
    let status = f.wait_state(id, "finished");
    assert_eq!(status["worker"]["assignment_id"], receipt["plan_id"]);
    assert_eq!(status["result"], "passed");
    assert_eq!(status["publication"], "published");
    assert_eq!(status["cleanup"], "confirmed");
    f.calls(&ALL);
    status
}

#[test]
fn assignment_preview_has_no_answer_and_duplicate_submission_keeps_the_receipt() {
    let f = project();
    let root = f.root.path();
    finish(
        &mut f.client("tho validate --project draft/tho.toml --environment ordered.toml"),
        "",
    );
    let preview = f
        .client("tho plan propose --project draft/tho.toml --environment ordered.toml --json")
        .output()
        .unwrap();
    assert!(preview.status.success(), "{preview:?}");
    let text = String::from_utf8(preview.stdout).unwrap();
    let plan: Value = serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap();
    assert_eq!(plan["input_sha256"].as_object().unwrap().len(), 4);
    assert_eq!(
        plan["input_sha256"]["baseline"],
        bundle::digest(b"original")
    );
    assert!(plan["effective"].get("submission").is_none());
    assert_eq!(
        plan["effective"]["assignment"]["runtime"],
        "scripted-ordered"
    );
    assert_eq!(plan["candidate"], "pending");
    assert_eq!(
        plan["effective"]["assignment"]["max_event_bytes"],
        worker::EVENT_LIMIT
    );
    assert!(!root.join(".tho").exists());
    f.calls(&[]);
    assert!(read_log(&f, "workers").is_empty());
    let mut service = f.configured("", &[("THO_TEST_LOSE_REPLY", "1")]);
    let receipt = f.json(SUBMIT);
    assert_eq!(receipt["plan_id"], plan["plan_id"]);
    let view = finished(&f, &receipt);
    assert_eq!(receipt, f.json(SUBMIT));
    assert_eq!(
        view["worker"]["candidate_sha256"],
        bundle::digest(include_bytes!("../../../../../examples/dedup/ordered.go"))
    );
    assert_eq!(read_log(&f, "workers").len(), 1);
    assert_eq!(read_log(&f, "publications").len(), 1);
    assert_eq!(f.record()["version"], 3);
    assert_eq!(
        fs::read(root.join("checkout/reference")).unwrap(),
        b"local edits"
    );
    finish(
        &mut f.client(&SUBMIT.replace("ordered.toml", "sorted.toml")),
        "conflicting submission",
    );
    service.stop(&f);
}

#[test]
fn accepted_assignment_survives_owner_loss_before_worker_dispatch() {
    let f = project();
    let root = f.root.path();
    let mut owner = f.serve("dispatch");
    let submit = f.client(SUBMIT).stdout(Stdio::piped()).spawn().unwrap();
    owner.checkpoint("dispatch");
    let waiting = f.json("tho status result --json");
    assert_eq!(waiting["service_health"], "unknown");
    assert_eq!(waiting["worker"]["attempts"], json!([]));
    assert!(waiting["worker"]["candidate_sha256"].is_null());
    assert!(waiting["outstanding"].is_null());
    owner.crash();
    let reply = submit.wait_with_output().unwrap();
    assert!(reply.status.success(), "{reply:?}");
    let receipt = status_json(reply);
    let id = receipt["run_id"].as_str().unwrap();

    for key in ["run_id", "plan_id", "deadline_unix_ms"] {
        assert_eq!(receipt[key], waiting[key]);
    }

    for name in ["draft", "checkout", "source", "git", "ordered.toml"] {
        fs::rename(root.join(name), root.join(format!("absent-{name}"))).unwrap();
    }

    finish(&mut f.client(&format!("tho attach {id}")), "");
    let view = f.json(&format!("tho status {id} --json"));
    assert_eq!(view["state"], "interrupted");
    assert_eq!(view["worker"], waiting["worker"]);
    assert!(read_log(&f, "workers").is_empty());
    f.calls(&[]);
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let result = finished(&f, &receipt);
    assert_eq!(result["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(read_log(&f, "workers").len(), 1);
    assert_eq!(read_log(&f, "publications"), ["published"]);
    finish(&mut f.client("tho daemon stop"), "");
}

fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

fn dirty_tree(source: &Path) -> Vec<Vec<u8>> {
    let edits = git(source, &["status", "--porcelain=v1"]);
    assert_eq!(edits, b"MM baseline.go\n?? notes\n");
    vec![
        edits,
        git(source, &["ls-files", "--stage"]),
        fs::read(source.join("baseline.go")).unwrap(),
        fs::read(source.join("notes")).unwrap(),
    ]
}

fn git_project() -> Fixture {
    let f = Fixture::new();
    let root = f.root.path();
    let output = Command::new("./scripts/init-worker.sh")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("TMPDIR", root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lab = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    fs::remove_dir_all(root.join("source")).unwrap();

    for name in ["source", "checks", "ordered.toml", "sorted.toml"] {
        fs::rename(lab.join(name), root.join(name)).unwrap();
    }

    fs::rename(lab.join("research"), root.join("draft")).unwrap();
    let source = root.join("source");
    assert_eq!(git(&source, &["ls-files"]), b"baseline.go\n");
    fs::write(source.join("baseline.go"), "staged edit").unwrap();
    git(&source, &["add", "baseline.go"]);
    fs::write(source.join("baseline.go"), "unstaged edit").unwrap();
    fs::write(source.join("notes"), "untracked edit").unwrap();
    f
}

fn observe(reader: impl Read, needle: &str) {
    let mut reader = BufReader::new(reader);
    let mut line = String::new();
    loop {
        assert_ne!(
            reader.read_line(&mut line).unwrap(),
            0,
            "observer exited before {needle}"
        );

        if line.contains(needle) {
            return;
        }

        line.clear();
    }
}

pub(super) fn terminal_pair() -> (File, File) {
    use rustix::fs::{Mode, OFlags, open};
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::os::unix::ffi::OsStrExt;
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let path = ptsname(&master, vec![]).unwrap();
    let slave = open(
        std::ffi::OsStr::from_bytes(path.as_bytes()),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    (master.into(), slave.into())
}

fn redeliver(f: &Fixture, index: usize) {
    let before = fs::read(f.database()).unwrap();
    let mut saved = Store::open(&f.out, false).unwrap();
    let attempt = saved.journal.worker_attempts[index].clone();
    let done = attempt.completion.unwrap();
    let capture = Capture {
        status: done.status,
        stdout: done.stdout.bytes().to_vec(),
        stderr: done.stderr.bytes().to_vec(),
    };
    let answer = worker::Answer {
        submission: fs::read(f.out.join("submission.json")).unwrap(),
        candidate: fs::read(f.out.join("candidate")).unwrap(),
    };
    let err = saved
        .complete_worker(
            &attempt.owner,
            &attempt.id,
            Duration::from_millis(done.elapsed_ms),
            &capture,
            &worker::Observation::default(),
            Ok(answer),
        )
        .unwrap_err();
    assert!(err.to_string().contains("stale or duplicate"));
    drop(saved);
    assert_eq!(fs::read(f.database()).unwrap(), before);
}

fn exercise(go: bool) {
    let f = if go { git_project() } else { project() };
    let root = f.root.path();
    let path = search_path(root, go);
    let source = root.join("source");
    let before = go.then(|| dirty_tree(&source));
    let away = root.join("elsewhere");
    fs::create_dir(&away).unwrap();
    let mut owner = f.serve("worker-accepted");
    mode(&f, "hold");
    let (mut master, slave) = terminal_pair();
    let mut terminal = f
        .client(&SUBMIT.replace(" --detach --json", ""))
        .env("THO_TEST_TERMINAL", "1")
        .env("PATH", &path)
        .stdin(slave.try_clone().unwrap())
        .stdout(slave)
        .spawn()
        .unwrap();
    wait_for(&f, "writer.ready");
    let live = f.json("tho list --json")[0].clone();
    let id = live["run_id"].as_str().unwrap();
    let attempt = live["outstanding"]["id"].as_str().unwrap();
    assert_eq!(live["step"], "worker");
    assert_eq!(live["outstanding"]["step"], "worker");
    assert_eq!(
        live["outstanding"]["owner"],
        live["worker"]["attempts"][0]["owner"]
    );
    assert_eq!(live["cleanup"], "owned");
    assert!(live["worker"]["candidate_sha256"].is_null());
    observe(&mut master, attempt);
    drop(master);
    let exit = terminal.wait().unwrap();
    assert!(
        exit.success() || exit.signal() == Some(libc::SIGHUP),
        "{exit:?}"
    );
    let mut watch = f
        .client(&format!("tho attach {id}"))
        .current_dir(&away)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    observe(watch.stdout.as_mut().unwrap(), attempt);
    kill(watch);
    let worker_log = read_log(&f, "workers");
    assert_eq!(
        worker_log,
        vec![format!("{} {attempt}", live["plan_id"].as_str().unwrap())]
    );
    fs::write(root.join("release"), "settle").unwrap();
    owner.checkpoint("worker-accepted");
    let accepted = f.json(&format!("tho status {id} --json"));

    for key in ["run_id", "plan_id", "deadline_unix_ms"] {
        assert_eq!(accepted[key], live[key]);
    }

    assert_eq!(accepted["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(accepted["worker"]["attempts"][0]["disposition"], "accepted");
    assert_eq!(accepted["required"], "version");
    assert_eq!(
        accepted["worker"]["candidate_sha256"],
        bundle::digest(include_bytes!("../../../../../examples/dedup/ordered.go"))
    );
    f.calls(&[]);
    assert!(read_log(&f, "publications").is_empty());
    owner.crash();

    // The owner died before normal RAII cleanup. The log and journal, not
    // these scratch copies, must be enough for every remaining operation.
    let mut writers = 0;

    for entry in fs::read_dir(f.database().parent().unwrap()).unwrap() {
        let dir = entry.unwrap().path();
        if dir.is_dir()
            && dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".tho-")
        {
            if dir.join("candidate.go").is_file() {
                writers += 1;
            }

            fs::remove_dir_all(dir).unwrap();
        }
    }

    assert_eq!(writers, 1);
    let archive = root.join("archive");
    fs::create_dir(&archive).unwrap();
    let mut originals = vec!["draft", "source", "ordered.toml", "sorted.toml"];

    if go {
        originals.push("checks");
    } else {
        originals.extend(["checkout", "git"]);
    }

    for name in &originals {
        fs::rename(root.join(name), archive.join(name)).unwrap();
    }

    let offline = f.json("tho list --json")[0].clone();
    assert_eq!(offline["service_health"], "offline");
    let command_away = |args: &str| {
        let mut cmd = f.client(args);
        cmd.current_dir(&away).env("PATH", &path);
        cmd
    };
    finish(&mut command_away(&format!("tho attach {id}")), "");
    let inspect = status_json(
        command_away(&format!("tho status {id} --json"))
            .output()
            .unwrap(),
    );

    for key in ["run_id", "plan_id", "deadline_unix_ms", "worker"] {
        assert_eq!(offline[key], accepted[key]);
        assert_eq!(inspect[key], accepted[key]);
    }

    assert_eq!(inspect["state"], "interrupted");
    assert!(inspect["completed"].as_array().unwrap().is_empty());
    f.calls(&[]);
    assert_eq!(read_log(&f, "workers"), worker_log);
    let resume = format!("tho resume --trust-local {id}");
    finish(&mut command_away(&resume), "");
    let recovered = finished(&f, &accepted);
    assert_eq!(recovered["worker"], accepted["worker"]);
    assert_eq!(recovered["deadline_unix_ms"], accepted["deadline_unix_ms"]);
    let record = f.record();
    assert_eq!(record["worker"]["run_id"], id);
    assert_eq!(
        record["worker"]["deadline_unix_ms"],
        accepted["deadline_unix_ms"]
    );
    assert_eq!(record["worker"]["attempts"][0]["id"], attempt);
    assert_eq!(
        record.pointer("/worker/attempts/0/usage"),
        Some(&Value::Null)
    );
    assert_eq!(
        record["input_sha256"]["candidate"],
        accepted["worker"]["candidate_sha256"]
    );
    let bytes = fs::read(f.out.join("record.json")).unwrap();
    finish(&mut command_away(&resume), "");
    redeliver(&f, 0);
    assert_eq!(fs::read(f.out.join("record.json")).unwrap(), bytes);
    assert_eq!(read_log(&f, "workers"), worker_log);
    assert_eq!(read_log(&f, "publications"), ["published"]);
    f.calls(&ALL);
    println!(
        "ordered {id} assignment/attempt {} deadline {} digest {}. Worker 1, evaluator {ALL:?}, publication 1. Attach, repeated resume and duplicate completion added zero calls.",
        worker_log[0], live["deadline_unix_ms"], accepted["worker"]["candidate_sha256"]
    );

    for name in &originals {
        fs::rename(archive.join(name), root.join(name)).unwrap();
    }

    mode(&f, "");
    let submit = SUBMIT
        .replace("ordered.toml", "sorted.toml")
        .replace("--out result", "--out sorted");
    let second = status_json(f.client(&submit).env("PATH", &path).output().unwrap());
    let sorted = f.wait_state(second["run_id"].as_str().unwrap(), "finished");
    assert_eq!(sorted["result"], "rejected");
    assert_eq!(sorted["worker"]["claim"], accepted["worker"]["claim"]);
    assert_eq!(sorted["worker"]["runtime"], "scripted-sorted");
    let output = root.join("sorted");

    for name in ["baseline", "contract.json", "evaluate.sh", "evaluator"] {
        assert_eq!(
            fs::read(f.out.join(name)).unwrap(),
            fs::read(output.join(name)).unwrap()
        );
    }

    for text in [
        "[3, 1, 3, 2]",
        "[3, 1, 2]",
        "[1, 2, 3]",
        "skipped",
        "preserves first-occurrence order",
        "Worker claim",
    ] {
        assert!(
            fs::read_to_string(output.join("report.txt"))
                .unwrap()
                .contains(text),
            "{text}"
        );
    }

    assert!(!output.join("candidate-time.stdout").exists());
    let workers = read_log(&f, "workers");
    assert_eq!(workers.len(), 2);
    assert_eq!(
        workers[1],
        format!(
            "{} {}",
            second["plan_id"].as_str().unwrap(),
            sorted["worker"]["attempts"][0]["id"].as_str().unwrap()
        )
    );
    assert_eq!(read_log(&f, "publications").len(), 2);
    f.calls(&[&ALL[..], &ALL[..3]].concat());
    println!(
        "sorted {} assignment/attempt {} deadline {} digest {}. Worker 1, evaluator {:?}, timings 0. Expected [3,1,2], observed [1,2,3].",
        second["run_id"],
        workers[1],
        second["deadline_unix_ms"],
        sorted["worker"]["candidate_sha256"],
        &ALL[..3]
    );

    if let Some(before) = before {
        assert_eq!(dirty_tree(&source), before);
        println!("Staged, unstaged and untracked edits preserved.");
    }

    finish(&mut f.client("tho daemon stop"), "");
    let copy = tempdir().unwrap();

    for (src, name) in [(&f.out, "ordered"), (&output, "sorted")] {
        copy_files(src, &copy.path().join(name));
    }

    let original = root.to_path_buf();
    drop(f);
    assert!(!original.exists());
    replay_pair(copy.path(), go, "ordered", "sorted");
}

#[test]
fn recover_after_acceptance_and_replay_away_from_state() {
    exercise(false);
}

#[test]
#[ignore = "explicit local Git and Go qualification with release replay"]
fn generated_go() {
    exercise(true);
}
