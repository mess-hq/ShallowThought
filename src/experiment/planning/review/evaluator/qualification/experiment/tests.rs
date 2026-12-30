//! Exercise the documented wire format without starting a collector or guard.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;
use collector::Collector;
use protocol::Observations;
use serde_json::{Value, json};

#[test]
fn a_pause_between_grant_and_local_samples_keeps_the_remaining_scan_time() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    let base = Instant::now();
    let window = 0..5_000_000;
    let time = Cell::new(0);
    let sample = || time.replace(3_000_000);
    let until =
        collector::scan_deadline(&window, sample, || base + Duration::from_micros(sample()))
            .unwrap();
    // The independent grant gate still closes at the original end, even
    // if a late local sample would give us more time.
    let open = |at| base + Duration::from_micros(at) < until && window.contains(&at);
    assert!(open(3_000_000));
    assert!(open(4_999_999));
    assert!(!open(5_000_000));
    assert!(collector::scan_deadline(&window, || window.end, Instant::now).is_none());
}

fn example() -> Setup {
    let guide = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/collection.md"));
    let setup: Setup = serde_json::from_str(
        guide
            .split("```json")
            .nth(1)
            .unwrap()
            .split("```")
            .next()
            .unwrap(),
    )
    .unwrap();
    setup.validate().unwrap();
    setup
}

#[test]
fn operator_files_must_be_private_local_and_match_the_displayed_image() {
    let home = tempfile::tempdir().unwrap();
    let terms = home.path().join("collection.json");
    let image = home.path().join("collector");
    let mut bytes = [0; 20];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[18] = 183;
    let mut setup = example();
    setup.collector_sha256 = digest(&bytes);
    fs::write(&terms, serde_json::to_vec(&setup).unwrap()).unwrap();
    fs::set_permissions(&terms, fs::Permissions::from_mode(0o600)).unwrap();
    let open = || Collector::open(home.path());
    assert!(open().is_err());
    fs::write(&image, bytes).unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(open().unwrap().setup, setup.clone().into());

    fs::set_permissions(&image, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(open().is_err());
    fs::set_permissions(&image, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&image, [bytes.as_slice(), &[1]].concat()).unwrap();
    assert!(open().is_err());
    fs::write(&image, bytes).unwrap();

    let other = home.path().join("other");
    fs::hard_link(&image, &other).unwrap();
    assert!(open().is_err());
    fs::remove_file(&image).unwrap();
    symlink(&other, &image).unwrap();
    assert!(open().is_err());
    fs::remove_file(&image).unwrap();
    fs::rename(&other, &image).unwrap();
    assert!(open().is_ok());
    fs::write(&terms, " ".repeat(16 * 1024 + 1)).unwrap();
    assert!(open().is_err());
}

fn response(index: usize) -> (String, Value) {
    let setup = example();
    let request = protocol::request("experiment", &setup, index).unwrap();
    let sent: Value = serde_json::from_slice(&request).unwrap();
    let sha = digest(&request);
    let mut scan = json!({
        "id": sent["id"], "workload": sent["workload"], "round": 1,
        "tool": sent["tool"], "exit": 0, "allocated_bytes": 0, "user_us": 25,
        "system_us": 5, "wall_us": 1000, "stacks": "user", "samples":{"other":1}
    });

    if sent["tool"] == "sweep" {
        scan["identity_check"] = json!(true);
        scan["automount_check"] = json!(true);
        scan["samples"] = json!({"polling":0,"construction":0,"mixed":0,"other":1});
    }

    let reply = json!({"request_sha256": sha, "observed":setup, "observation":scan});
    (sha, reply)
}

#[test]
fn malformed_or_impossible_samples_do_not_advance_the_checked_prefix() {
    let setup = example();
    let mut result = Observations::empty();
    let (sha, first) = response(0);

    for (field, value) in [
        ("/observed/sampler_sha256", json!("f".repeat(64))),
        ("/observed/workers", json!(1)),
        ("/request_sha256", json!("0".repeat(64))),
        ("/observation/tool", json!("gdu")),
        ("/observation/id", json!("o3")),
        ("/observation/stacks", json!("kernel")),
        ("/observation/exit", json!(1)),
        ("/observation/system_us", json!(-1)),
        ("/observation/wall_us", json!(2000)),
        ("/observation/samples/mixed", Value::Null),
        ("/observation/samples/other", json!(1001)),
        ("/observation/samples/other", json!(0)),
        ("/observation/identity_check", json!(false)),
    ] {
        let mut wrong = first.clone();
        *wrong.pointer_mut(field).unwrap() = value;
        assert!(
            result
                .push(&setup, &sha, 1, &serde_json::to_vec(&wrong).unwrap())
                .is_err(),
            "{field}"
        );
    }

    let mut missing = first.clone();
    missing["observation"]["samples"]
        .as_object_mut()
        .unwrap()
        .remove("polling");
    let duplicate = first
        .to_string()
        .replace("\"round\":1", "\"round\":1,\"round\":1");
    let unknown = first
        .to_string()
        .replace("\"round\":1", "\"round\":1,\"path\":1");

    for invalid in [duplicate, unknown, missing.to_string(), "[]".into()] {
        assert!(result.push(&setup, &sha, 1, invalid.as_bytes()).is_err());
    }

    assert!(result.input().is_err());

    for i in 0..4 {
        let (sha, current) = response(i);

        if current["observation"]["tool"] == "gdu" {
            let mut wrong = current.clone();
            wrong["observation"]["samples"]["mixed"] = json!(0);
            assert!(
                result
                    .push(&setup, &sha, 1, &serde_json::to_vec(&wrong).unwrap())
                    .is_err()
            );
        }

        result
            .push(&setup, &sha, 1, &serde_json::to_vec(&current).unwrap())
            .unwrap();
    }

    assert!(!result.input().unwrap().contains("request_sha256"));
    assert!(
        result
            .push(&setup, &sha, 1, &serde_json::to_vec(&first).unwrap())
            .is_err()
    );
}

#[test]
fn malformed_setup_or_open_ended_budgets_are_not_offered() {
    let mut settings = example();
    settings.scan_ms = 0;
    assert!(settings.validate().is_err());
    settings.scan_ms = 2000;
    settings.total_ms = 1500;
    assert!(settings.validate().is_err());
    settings.total_ms = go::WINDOW_MS + 1;
    assert!(settings.validate().is_err());
    settings.total_ms = go::WINDOW_MS;
    settings.host.push('\n');
    assert!(settings.validate().is_err());
    settings.host = "host".into();
    settings.wide_sha256.clone_from(&settings.tree_sha256);
    assert!(settings.validate().is_err());
}
