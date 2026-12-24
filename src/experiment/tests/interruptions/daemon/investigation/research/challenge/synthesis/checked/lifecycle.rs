//! Restart with only the durable journal and the external process log.

use super::*;

fn grant(id: &str) -> String {
    format!("tho resume --trust-local --environment operator.toml --allow-provider claude {id}")
}

#[test]
fn loss_after_login_or_delivery_blocks_the_slot_without_claiming_the_prompt_unsent() {
    for (point, count) in [
        ("research-login", 4),
        ("research-handoff", 6),
        ("synthesis-login", 19),
        ("synthesis-handoff", 21),
    ] {
        let f = fixture_for("brief");
        let mut owner = f.serve(point);
        let id = begin(&f);
        owner.checkpoint(point);
        let before = f.snapshot();
        owner.crash();
        let view = f.json(&format!("tho status {id} --json"));
        assert_eq!(view["state"], "blocked");
        assert_eq!(view["cleanup"], "unconfirmed");
        assert_eq!(view["outstanding"], before["outstanding"]);
        assert_eq!(view["finding"], before["finding"]);

        let pending = if point.starts_with("research") {
            &view["turns"][0]
        } else {
            attempt(&view)
        };

        assert_eq!(view["outstanding"]["id"], pending["id"]);
        assert!(pending["completion"].is_null());
        let mut fresh = f.serve("");
        f.wait_state(&id, "blocked");

        for command in [
            grant(&id),
            format!("tho resume --trust-local {id}"),
            format!(
                "tho retry --trust-local {id} {}",
                pending["id"].as_str().unwrap()
            ),
        ] {
            finish(&mut f.client(&command), "cleanup unconfirmed");
        }

        let another = submit(&f).replace("--out result", "--out another --detach");
        finish(&mut f.client(&another), "slot held");
        fresh.stop(&f);
        assert_eq!(f.snapshot()["outstanding"], before["outstanding"]);
        assert!(!f.out.exists());
        f.calls(&FULL[..count]);
    }
}

#[test]
fn a_settled_choice_permits_its_pair_then_requires_matching_renewal() {
    let f = fixture_for("brief");
    let mut owner = f.serve("research-committed-1");
    let id = begin(&f);
    owner.checkpoint("research-committed-1");
    owner.crash();
    let before = f.snapshot();
    f.calls(&FULL[..6]);
    let mut fresh = f.serve("");
    let local = format!("tho resume --trust-local {id}");
    finish(&mut f.client(&local), "");
    let paused = f.wait_state(&id, "paused");
    assert_eq!(paused["turns"], before["turns"]);
    assert_eq!(paused["finding"]["pending_research"], "challenge");
    let instruction = paused["next_action"].as_str().unwrap();
    assert!(
        instruction.contains("--allow-provider claude"),
        "{instruction}"
    );
    finish(&mut f.client(&local), "--allow-provider claude");
    let command = grant(&id);
    finish(
        &mut f.client(&command.replace("provider claude", "provider codex")),
        "matching Codex",
    );
    finish(
        &mut f.client(&command.replace("--trust-local ", "")),
        "unstarted assignment",
    );
    let root = f.root.path();
    let settings = root.join("operator.toml");
    fs::write(&settings, CLAUDE.replace("reader", "new-reader")).unwrap();
    finish(&mut f.client(&command), "matching environment");
    fs::write(&settings, CLAUDE).unwrap();

    // A different account directory changes no public plan field.
    finish(
        f.client(&command)
            .env("CLAUDE_CONFIG_DIR", root.join("other")),
        "matching environment",
    );
    f.calls(&FULL[..8]);
    finish(&mut f.client(&command), "");
    let after = f.wait_state(&id, "finished");
    assert_eq!(after["turns"][0], before["turns"][0]);
    assert_eq!(after["deadline_unix_ms"], before["deadline_unix_ms"]);
    assert_eq!(after["result"], "rejected");
    fresh.stop(&f);
    f.calls(FULL);
}

#[test]
fn a_brief_is_never_bypassed_on_restart_and_settles_only_once() {
    for (point, renew) in [
        ("synthesis-ready", true),
        ("synthesis-ready", false),
        ("synthesis-committed", false),
    ] {
        let f = fixture_for("brief");
        let mut owner = f.serve(point);
        let id = begin(&f);
        owner.checkpoint(point);
        owner.crash();
        let root = f.root.path();
        fs::remove_dir_all(root.join("source")).unwrap();

        if !renew {
            fs::remove_file(root.join("operator.toml")).unwrap();
            fs::remove_file(root.join("research-double")).unwrap();
        }

        let before = f.json(&format!("tho status {id} --json"));
        let mut fresh = f.serve("");

        if point == "synthesis-ready" {
            let ready = f.wait_state(&id, "interrupted");
            assert_eq!(ready["required"], "synthesis");
            assert!(
                ready["next_action"]
                    .as_str()
                    .unwrap()
                    .contains("--allow-provider claude")
            );
            assert!(!f.out.exists());
            f.calls(&FULL[..18]);

            let command = if renew {
                grant(&id)
            } else {
                format!("tho resume --trust-local {id}")
            };

            finish(&mut f.client(&command), "");
        }

        let after = f.wait_state(&id, "finished");
        fresh.stop(&f);

        for key in [
            "finding",
            "result",
            "turns",
            "deadline_unix_ms",
            "completed",
            "plan_id",
        ] {
            assert_eq!(before[key], after[key]);
        }

        if point == "synthesis-committed" {
            assert_eq!(before["synthesis"], after["synthesis"]);
        }

        if point == "synthesis-ready" && !renew {
            assert!(summary(&f).contains("local-only resume"));
            f.calls(&FULL[..18]);
        } else {
            assert!(attempt(&after)["completion"]["disposition"]["accepted"].is_object());
            f.calls(FULL);
        }

        verification::check_views(&f.out);
        assert_eq!(
            fs::read_to_string(root.join("publications")).unwrap(),
            "published\n"
        );
    }
}
