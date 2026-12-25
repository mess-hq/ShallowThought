//! Stop the foreground client's first status request between its SQLite
//! snapshot and the destination check. Only the worker reads daemon stdin.

use std::os::unix::fs::MetadataExt;

use super::*;

fn start_wait(f: &Fixture, owner: &mut Daemon) -> Daemon {
    let mut client = f.observer(&format!("{} --foreground", submit(f)), "foreground-poll");
    client.checkpoint("foreground-poll");
    owner.checkpoint("synthesis-committed");
    client.release();
    owner.checkpoint("pre-intent");
    assert_eq!(f.snapshot()["publication"], "unpublished");
    assert!(!f.out.exists());
    f.calls(FULL);
    client
}

// Only another foreground iteration proves that the client consumed a
// watching reply. Transport retries stay inside the same iteration.
fn next_poll(client: &mut Daemon) -> Result<(), String> {
    let line = announcement(&mut client.0, "foreground-poll");

    if line == "ready foreground-poll\n" {
        return Ok(());
    }

    assert!(line.starts_with("tho: UNRESOLVED") && line.ends_with("    blocked\n"));
    let until = Instant::now() + Duration::from_secs(15);
    let mut diagnostic = Vec::new();

    loop {
        let left = until.saturating_duration_since(Instant::now());
        assert!(!left.is_zero() && client.announces_within(left));
        let mut buf = [0; 4096];
        let n = client.0.stderr.as_mut().unwrap().read(&mut buf).unwrap();

        if n == 0 {
            break;
        }

        diagnostic.extend_from_slice(&buf[..n]);
    }

    assert_eq!(client.exit_status().code(), Some(1));
    let text = String::from_utf8(diagnostic).unwrap();
    let publication = text
        .lines()
        .find_map(|s| s.strip_prefix("Publication  "))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    Err(format!(
        "foreground exit 1: UNRESOLVED, blocked, publication {publication}"
    ))
}

#[test]
fn foreground_observes_publication_in_order() {
    wait_through_cleanup("pre-intent");
}

#[test]
fn foreground_waits_when_rename_overtakes_the_reader() {
    wait_through_cleanup("rename");
}

#[test]
fn foreground_waits_when_acknowledgement_overtakes_the_reader() {
    wait_through_cleanup("cleanup");
}

fn wait_through_cleanup(first_read: &str) {
    let f = fixture_for("brief");
    let mut owner = f.serve("synthesis-committed,pre-intent,prepared,rename,cleanup");
    let mut client = start_wait(&f, &mut owner);
    let mut watching = false;
    let id = f.snapshot()["run_id"].as_str().unwrap().to_owned();

    for (phase, publication, state) in [
        ("pre-intent", "unpublished", "publishing"),
        ("prepared", "prepared", "publishing"),
        ("rename", "unacknowledged", "publishing"),
        ("cleanup", "published", "settling"),
    ] {
        if phase != "pre-intent" {
            owner.release();
            owner.checkpoint(phase);
        }

        if matches!(phase, "rename" | "cleanup") {
            once(&f);
            verify(&f.out, false).unwrap();
        } else {
            assert!(!f.out.exists());
        }

        let db = fs::read(f.database()).unwrap();
        let path = f.snapshot();
        assert_eq!(path["publication"], publication);
        assert_eq!(path["state"], state);

        if phase == first_read {
            f.release_reader();
            watching = true;
        } else if watching {
            client.release();
        } else {
            continue;
        }

        next_poll(&mut client).unwrap();
        let view = f.json(&format!("tho status {id} --json"));
        assert_eq!(view["state"], state);
        assert_eq!(view["publication"], publication);
        f.assert_database_unchanged(&db, phase);
    }

    owner.release();
    let end = f.wait_state(&id, "finished");
    client.release();
    client.exited();
    owner.stop(&f);

    let text = fs::read_to_string(f.root.path().join("view")).unwrap();
    assert!(
        text.contains(&format!("{id}    finished")),
        "foreground did not finish after {first_read}"
    );
    assert_eq!(end["result"], "rejected");
    assert_eq!(end["cleanup"], "confirmed");
    assert_eq!(f.record()["version"], 10);
    verify(&f.out, false).unwrap();
    f.calls(FULL);
    once(&f);
}

#[test]
fn path_inspection_rebuilds_the_whole_view_after_publication() {
    inspect_publication("pre-intent", false);
}

#[test]
fn publication_on_the_same_inode_after_read_commit_is_visible() {
    inspect_publication("read-committed", false);
}

#[test]
fn database_replacement_after_read_commit_is_refused() {
    inspect_publication("read-committed", true);
}

fn database_identity(path: &Path) -> (u64, u64) {
    let meta = path.symlink_metadata().unwrap();
    assert!(meta.is_file());
    (meta.dev(), meta.ino())
}

fn inspect_publication(point: &str, replace: bool) {
    let f = fixture_for("brief");
    let mut owner = f.serve("synthesis-handoff");
    let id = begin(&f);
    owner.checkpoint("synthesis-handoff");
    let original = database_identity(&f.database());
    let reader = f.hold_path_reader(point);
    let before = f.snapshot();
    assert_eq!(before["publication"], "unpublished");
    assert_eq!(before["outstanding"]["step"], "synthesis");
    assert_eq!(before["cleanup"], "owned");
    owner.release();
    let end = f.wait_state(&id, "finished");
    assert_eq!(end["cleanup"], "confirmed");
    assert_eq!(end["publication"], "published");
    verify(&f.out, false).unwrap();
    owner.stop(&f);
    assert_eq!(database_identity(&f.database()), original);
    let published = f.snapshot();
    assert_eq!(published["run_id"], id);
    assert_eq!(published["publication"], "published");
    assert_eq!(published["state"], "finished");
    assert!(published["outstanding"].is_null());

    if replace {
        replace_after_commit(&f, reader, &published);
    } else {
        assert!(
            f.finish_read(reader) == published,
            "managed inspection retained stale fields"
        );
    }

    // A published view checks every bundle file against the frozen evidence.
    assert!(f.snapshot() == published, "published evidence changed");
    f.calls(FULL);
    once(&f);
}

fn replace_after_commit(f: &Fixture, mut reader: Daemon, published: &Value) {
    let db = fs::read(f.database()).unwrap();
    let copy = f.root.path().join("completed-copy");
    fs::copy(f.database(), &copy).unwrap();
    let replacement = database_identity(&copy);
    assert_ne!(replacement.1, database_identity(&f.database()).1);
    fs::rename(copy, f.database()).unwrap();
    assert_eq!(database_identity(&f.database()), replacement);
    f.assert_database_unchanged(&db, "database replacement");
    assert!(
        f.snapshot() == *published,
        "independent inspection disagreed"
    );

    f.release_reader();
    let exit = reader.exit_status();
    f.assert_database_unchanged(&db, "paused path inspection");
    assert_eq!(database_identity(&f.database()), replacement);
    let output = fs::read_to_string(f.root.path().join("view")).unwrap();

    if exit.success() {
        let line = output.lines().find(|s| s.starts_with('{')).unwrap();
        let view: Value = serde_json::from_str(line).unwrap();
        assert!(view == *published, "unexpected successful view");
        panic!("status exited 0 with the complete published view from a replacement database");
    }

    assert_eq!(exit.code(), Some(1));
    assert!(!output.contains('{'), "status emitted a payload on failure");
    let error = std::io::read_to_string(reader.0.stderr.as_mut().unwrap()).unwrap();
    assert!(
        error.trim() == "tho: run database changed during inspection",
        "reader did not report the database identity change"
    );
}

#[test]
fn foreground_still_blocks_a_foreign_destination_before_intent() {
    let f = fixture_for("brief");
    let mut owner = f.serve("synthesis-committed,pre-intent,cleanup");
    let mut client = start_wait(&f, &mut owner);
    fs::create_dir(&f.out).unwrap();
    fs::write(f.out.join("other"), "competitor").unwrap();
    let db = fs::read(f.database()).unwrap();
    f.release_reader();
    let failure = next_poll(&mut client).unwrap_err();
    assert!(failure.contains("publication Conflict"));
    f.assert_database_unchanged(&db, "foreign destination inspection");
    owner.release();
    owner.checkpoint("cleanup");
    f.assert_database_unchanged(&db, "foreign destination cleanup");
    owner.crash();

    let id = f.snapshot()["run_id"].as_str().unwrap().to_owned();
    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["state"], "blocked");
    assert_eq!(offline["publication"], "conflict");
    let mut fresh = f.serve("");
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "conflicting destination",
    );
    fresh.stop(&f);
    f.assert_database_unchanged(&db, "foreign destination recovery");
    assert!(f.file("other") == "competitor", "foreign output changed");
    assert!(!f.root.path().join("publications").exists());
    f.calls(FULL);
}

#[test]
fn only_the_intended_bytes_can_be_acknowledged_after_a_rename() {
    let f = fixture_for("brief");
    let mut owner = f.serve("synthesis-committed,pre-intent,rename");
    let mut client = start_wait(&f, &mut owner);
    owner.release();
    owner.checkpoint("rename");
    once(&f);
    let db = fs::read(f.database()).unwrap();
    let report = f.file("report.txt");
    fs::write(f.out.join("report.txt"), "altered").unwrap();
    f.release_reader();
    let failure = next_poll(&mut client).unwrap_err();
    assert!(failure.contains("publication Conflict"));
    owner.crash();

    let id = f.snapshot()["run_id"].as_str().unwrap().to_owned();
    let resume = format!("tho resume --trust-local {id}");
    let mut fresh = f.serve("");
    finish(&mut f.client(&resume), "conflicting destination");
    assert!(f.file("report.txt") == "altered", "altered report changed");
    f.assert_database_unchanged(&db, "altered bundle recovery");

    fs::write(f.out.join("report.txt"), report).unwrap();
    assert_eq!(f.snapshot()["publication"], "unacknowledged");
    f.assert_database_unchanged(&db, "unacknowledged bundle inspection");
    finish(&mut f.client(&resume), "");
    assert_eq!(f.snapshot()["publication"], "published");
    verify(&f.out, false).unwrap();

    let acknowledged = fs::read(f.database()).unwrap();
    fs::rename(&f.out, f.root.path().join("away")).unwrap();
    let view = f.json(&format!("tho status {id} --json"));
    assert_eq!(view["state"], "blocked");
    assert_eq!(view["publication"], "missing");
    finish(&mut f.client(&resume), "published destination missing");
    fresh.stop(&f);
    assert_eq!(f.snapshot()["publication"], "missing");
    assert!(!f.out.exists());
    f.assert_database_unchanged(&acknowledged, "missing bundle recovery");
    f.calls(FULL);
    once(&f);
}

fn once(f: &Fixture) {
    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
}
