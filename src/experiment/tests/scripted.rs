//! Faults and an independent launch log inside the real scripted child.
//! This module is compiled only into the library test executable.

use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::*;

pub(super) fn configure(cmd: &mut Command) {
    cmd.args([
        "--exact",
        "experiment::tests::interruptions::worker",
        "--nocapture",
        "--format",
        "terse",
    ])
    .env("THO_TEST_MODE", "cli")
    .env("THO_TEST_ARGS", "tho scripted-worker");
    if let Some(dir) = std::env::var_os("THO_TEST_WORKER_DIR") {
        cmd.env("THO_TEST_WORKER_DIR", dir);
    }
}

fn root() -> PathBuf {
    std::env::var_os("THO_TEST_WORKER_DIR").unwrap().into()
}

fn mode() -> String {
    fs::read_to_string(root().join("mode")).unwrap_or_default()
}

pub(super) fn before_write(mut event: Event) -> Result<Event, Error> {
    let mut log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(root().join("workers"))?;
    writeln!(log, "{} {}", event.assignment_id, event.attempt_id)?;
    let mut files = fs::read_dir(".")?
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    files.sort();
    assert_eq!(files, ["assignment.json", "baseline.go"]);

    match mode().as_str() {
        "quota" => event.result = Response::Quota {},
        "unauthenticated" => event.result = Response::Unauthenticated {},
        "refused" => event.result = Response::Refused {},
        "retryable" | "invalid-retry" => event.result = Response::Retryable {},
        _ => {}
    }

    Ok(event)
}

fn hold(name: &str) {
    let root = root();
    let lock = File::create(root.join(name)).unwrap();
    lock.lock().unwrap();
    File::create(root.join(format!("{name}.ready"))).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !root.join("release").exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn descendant() {
    if std::env::var_os("THO_TEST_WORKER_DIR").is_some() {
        hold("descendant");
    }
}

pub(super) fn after_write(
    mut event: Event,
    output: &str,
    out: &mut impl Write,
) -> Result<Event, Error> {
    let mode = mode();

    if !mode.is_empty() {
        eprintln!("scripted fixture {mode}");
    }

    match mode.as_str() {
        "hold" => hold("writer"),
        "descendant" => {
            Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "experiment::worker::scripted::fixtures::descendant",
                    "--nocapture",
                ])
                .stdout(std::process::Stdio::null())
                .status()?;
        }
        "silent" => std::process::exit(0),
        "nonzero" => {
            serde_json::to_writer(&mut *out, &event)?;
            out.flush()?;
            std::process::exit(7);
        }
        "flood" => out.write_all(&vec![b'x'; LIMIT + 1])?,
        "flood-stderr" => std::io::stderr().write_all(&vec![b'x'; LIMIT + 1])?,
        "extra" => fs::write("other.go", "forbidden")?,
        "baseline" => fs::write("baseline.go", "edited")?,
        "assignment" => fs::write("assignment.json", "{}")?,
        "symlink" => {
            fs::remove_file(output)?;
            std::os::unix::fs::symlink("baseline.go", output)?;
        }
        "hardlink" => fs::hard_link(output, root().join("alias"))?,
        "missing" => fs::remove_file(output)?,
        "oversized" => File::create(output)?.set_len(bundle::FILE_LIMIT as u64 + 1)?,
        "mismatch" => fs::write(output, "package main\n")?,
        "empty" | "package-only" | "wrong-package" | "invalid-utf8" => {
            let bytes: &[u8] = match mode.as_str() {
                "package-only" => b"package main\n",
                "wrong-package" => b"package mainland\nfunc main() {}",
                "invalid-utf8" => b"package main\n\xff",
                _ => b"",
            };
            fs::write(output, bytes)?;
            if let Response::Completed {
                candidate_sha256, ..
            } = &mut event.result
            {
                *candidate_sha256 = digest(bytes);
            }
        }
        "wrong-attempt" => event.attempt_id = "stale".into(),
        "wrong-assignment" => event.assignment_id = "stale".into(),
        "duplicate-event" => serde_json::to_writer(&mut *out, &event)?,
        "worker-verdict" | "invalid-retry" => {
            let mut value = serde_json::to_value(event)?;
            value["result"]["verdict"] = "passed".into();
            serde_json::to_writer(&mut *out, &value)?;
            out.flush()?;
            std::process::exit(0);
        }
        "false-claim" => {
            if let Response::Completed { claim, .. } = &mut event.result {
                *claim = String::new();
            }
        }
        "long-event" => {
            if let Response::Completed { claim, .. } = &mut event.result {
                *claim = "x".repeat(super::super::EVENT_LIMIT);
            }
        }
        _ => {}
    }

    Ok(event)
}
