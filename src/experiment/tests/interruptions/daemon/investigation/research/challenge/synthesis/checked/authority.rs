//! Pause the real login subprocess or stop at the last instruction before
//! reacquiring the owner guard. Neither wait may hold up control requests.

use super::*;
use crate::experiment::store::now_ms;

const PHASES: [(&str, usize); 2] = [("research", 4), ("synthesis", 19)];

fn current<'a>(view: &'a Value, phase: &str) -> &'a Value {
    if phase == "research" {
        assert_eq!(view["turns"].as_array().unwrap().len(), 1);
        &view["turns"][0]
    } else {
        attempt(view)
    }
}

fn wait_for_login(f: &Fixture) {
    let limit = Instant::now() + Duration::from_secs(10);

    while !f.root.path().join("waiting").exists() {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn short_budget(f: &Fixture) {
    let path = f.root.path().join("source/choose.toml");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        body.replace("version = 1", "version = 1\nbudget_seconds = 5"),
    )
    .unwrap();
}

fn wait_until(deadline: &Value) {
    let remaining = deadline.as_u64().unwrap().saturating_sub(now_ms().unwrap());
    std::thread::sleep(Duration::from_millis(remaining + 5));
}

fn withheld(f: &Fixture, id: &str, phase: &str, before: &Value, reason: &str, count: usize) {
    let state = match (phase, reason) {
        ("research", "cancelled") => "cancelled",
        ("research", "expired") => "expired",
        _ => "finished",
    };

    let after = f.wait_state(id, state);
    let turn = current(&after, phase);
    assert_eq!(turn["id"], current(before, phase)["id"]);
    assert_eq!(turn["request_id"], current(before, phase)["request_id"]);
    assert_eq!(after["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert!(after["outstanding"].is_null());
    assert_eq!(after["cleanup"], "confirmed");
    let done = &turn["completion"];

    // Cancellation and expiry can reap the check before it confirms.
    // Neither that race nor a refusal after success delivers a prompt.
    if done["delivery"] == "login_unconfirmed" {
        assert!(matches!(reason, "cancelled" | "expired"));
    } else {
        assert_eq!(done["delivery"], reason, "{done}");
    }

    if matches!(reason, "expired" | "cancelled") {
        assert_eq!(done["disposition"], reason);
    } else {
        assert_eq!(done["disposition"]["failed"], "launch");
    }

    assert_eq!(after["finding"]["correctness"], "rejected");

    if phase == "synthesis" {
        assert_eq!(before["finding"], after["finding"]);
        assert_eq!(after["result"], "rejected");
    }

    verify(&f.out, true).unwrap();
    f.calls(&FULL[..count]);
}

#[test]
fn a_held_check_cannot_cross_pause_cancel_expiry_or_a_changed_selection() {
    for (phase, count) in PHASES {
        for action in [
            "pause",
            "cancel",
            "expire",
            "settings",
            "effort",
            "executable",
            "account",
        ] {
            let f = if action == "effort" {
                fixture_requesting("brief", "low")
            } else {
                fixture_for("brief")
            };

            let root = f.root.path();
            let hold = root.join(format!("hold-{phase}"));
            File::create(&hold).unwrap();

            if action == "expire" {
                short_budget(&f);
            }

            let mut owner = f.serve("");
            let id = begin(&f);
            wait_for_login(&f);
            f.calls(&FULL[..count]);
            let before = f.snapshot();
            assert_eq!(before["outstanding"]["step"], phase);

            let reason = match action {
                "pause" | "cancel" => {
                    finish(&mut f.client(&format!("tho {action} {id}")), "");
                    if action == "pause" {
                        "paused"
                    } else {
                        "cancelled"
                    }
                }
                "expire" => {
                    wait_until(&before["deadline_unix_ms"]);
                    "expired"
                }
                "settings" => {
                    fs::write(
                        root.join("operator.toml"),
                        CLAUDE.replace("reader", "other"),
                    )
                    .unwrap();
                    "changed"
                }
                "effort" => {
                    // The same profile, model and CLI ask for another level.
                    fs::write(root.join("operator.toml"), requesting("high")).unwrap();
                    "changed"
                }
                "executable" => {
                    let command = root.join("research-double");
                    let replacement = root.join("replacement");
                    fs::copy(&command, &replacement).unwrap();
                    fs::rename(replacement, command).unwrap();
                    "changed"
                }
                "account" => {
                    fs::create_dir(root.join(".claude")).unwrap();
                    "changed"
                }
                _ => unreachable!(),
            };

            fs::remove_file(hold).unwrap();
            withheld(&f, &id, phase, &before, reason, count);
            // Only the turns before the change ran, at the approved level.
            let earlier = usize::from(action == "effort" && phase == "synthesis") * 3;
            assert_eq!(efforts(&f), vec!["low"; earlier]);
            owner.stop(&f);
        }
    }
}

#[test]
fn loss_of_the_database_or_service_home_during_login_prevents_spawn() {
    for (phase, count) in PHASES {
        for name in [".result.tho", ".tho"] {
            let f = fixture_for("brief");
            let root = f.root.path();
            let hold = root.join(format!("hold-{phase}"));
            File::create(&hold).unwrap();
            let point = format!("{phase}-handoff");
            let mut owner = f.serve(&point);
            let id = begin(&f);
            wait_for_login(&f);
            let before = f.snapshot();
            let held = root.join(name);
            let moved = root.join("moved");
            fs::rename(&held, &moved).unwrap();
            fs::create_dir(&held).unwrap();
            fs::remove_file(hold).unwrap();
            owner.checkpoint(&point);
            f.calls(&FULL[..count]);
            fs::remove_dir(&held).unwrap();
            fs::rename(moved, held).unwrap();
            owner.release();
            withheld(&f, &id, phase, &before, "changed", count);
            owner.stop(&f);
        }
    }
}

#[test]
fn confirmation_never_overrides_a_concurrent_cancellation_or_deadline() {
    for (phase, count) in PHASES {
        for reason in ["cancelled", "expired"] {
            let f = fixture_for("brief");

            if reason == "expired" {
                short_budget(&f);
            }

            let point = format!("{phase}-login");
            let mut owner = f.serve(&point);
            let id = begin(&f);
            owner.checkpoint(&point);
            let before = f.snapshot();

            if reason == "cancelled" {
                finish(&mut f.client(&format!("tho cancel {id}")), "");
            } else {
                wait_until(&before["deadline_unix_ms"]);
            }

            owner.release();
            withheld(&f, &id, phase, &before, reason, count);
            assert_eq!(
                current(&f.snapshot(), phase)["completion"]["delivery"],
                reason
            );
            owner.stop(&f);
        }
    }
}

#[test]
fn a_changed_database_blocks_delivery_even_with_the_same_in_memory_owner() {
    for (phase, count) in PHASES {
        for schema in [false, true] {
            change_database(phase, count, schema);
        }
    }
}

fn change_database(phase: &str, count: usize, schema: bool) {
    let f = fixture_for("brief");
    let login = format!("{phase}-login");
    let handoff = format!("{phase}-handoff");
    let mut owner = f.serve(&format!("{login},{handoff}"));
    let id = begin(&f);
    owner.checkpoint(&login);
    let before = f.snapshot();
    let request = current(&before, phase)["request_id"].as_str().unwrap();
    let changed = "a".repeat(64);

    let set_version = |v: i64| {
        Connection::open(f.database())
            .unwrap()
            .pragma_update(None, "user_version", v)
            .unwrap()
    };

    if schema {
        set_version(9);
    } else {
        f.rewrite_journal(|text| {
            assert!(text.contains(request));
            text.replace(request, &changed)
        });
    }

    owner.release();
    owner.checkpoint(&handoff);
    f.calls(&FULL[..count]);

    if schema {
        set_version(10);
    } else {
        f.rewrite_journal(|text| text.replace(&changed, request));
    }

    owner.release();
    withheld(&f, &id, phase, &before, "changed", count);
    owner.stop(&f);
}

#[test]
#[ignore = "waits for the full 60-second brief limit"]
fn brief_deadline_is_independent_of_the_later_campaign_deadline() {
    let f = fixture_for("brief");
    let mut owner = f.serve("synthesis-login");
    let id = begin(&f);
    owner.checkpoint("synthesis-login");
    let before = f.snapshot();
    let deadline = &attempt(&before)["deadline_unix_ms"];
    assert!(deadline.as_u64().unwrap() < before["deadline_unix_ms"].as_u64().unwrap());
    wait_until(deadline);
    owner.release();
    withheld(&f, &id, "synthesis", &before, "expired", 19);
    assert_eq!(attempt(&f.snapshot())["completion"]["delivery"], "expired");
    owner.stop(&f);
}
