//! The daemon must recheck the actual login, even after an operator's
//! successful preflight. Both checks use the production adapter.

use super::*;

const PREFLIGHT: &str = "tho preflight claude --environment claude.toml";
const REFUSED: &str = "subscription authentication unconfirmed";

fn denial_cases(approved: &Value) -> [(&'static str, String); 15] {
    let change = |field: &str, v| {
        let mut status = approved.clone();
        status[field] = v;
        status.to_string()
    };

    [
        ("normal", change("authMethod", json!("api_key"))),
        ("normal", change("authMethod", json!("oauth_token"))),
        (
            "normal",
            change("apiKeySource", json!("/login managed key")),
        ),
        ("normal", change("loggedIn", json!(false))),
        ("normal", change("subscriptionType", Value::Null)),
        ("normal", change("apiProvider", json!("gateway"))),
        ("normal", change("storedClaudeAiLogin", json!(false))),
        (
            "normal",
            change("loginExpiresAt", json!("2000-01-01T00:00:00.000Z")),
        ),
        ("normal", "{".into()),
        ("normal", format!("{approved}{approved}")),
        ("check-exit", approved.to_string()),
        ("check-stderr", approved.to_string()),
        ("check-file", approved.to_string()),
        ("check-flood", approved.to_string()),
        ("check-pipe", approved.to_string()),
    ]
}

fn assert_private_refusal(f: &Fixture, n: usize) {
    let root = f.root.path();
    let manual = f.client(PREFLIGHT).output().unwrap();
    assert!(!manual.status.success());
    assert!(String::from_utf8_lossy(&manual.stderr).contains(REFUSED));

    for stream in [manual.stdout, manual.stderr] {
        no_leaks(&String::from_utf8_lossy(&stream), root);
    }

    assert_eq!(read_log(f, "preflights").len(), 2 + 2 * n);
    assert!(read_log(f, "receipts").is_empty());
    let name = format!("denied{n}");
    let cmd = Claude
        .submit()
        .replace("--out result", &format!("--out {name}"));
    let receipt = f.json(&cmd);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "worker_failed");
    assert!(view["latest"].as_str().unwrap().contains(REFUSED));
    assert_eq!(view["cleanup"], "confirmed");
    assert_eq!(view["publication"], "unpublished");
    assert!(view["worker"]["candidate_sha256"].is_null());
    assert_eq!(view["worker"]["attempts"].as_array().unwrap().len(), 1);
    assert!(view["worker"]["attempts"][0]["usage"].is_null());
    no_leaks(&view["worker"].to_string(), root);

    let saved = Store::open(&root.join(name), true).unwrap();
    let attempts = &saved.journal.worker_attempts;
    no_leaks(&serde_json::to_string(attempts).unwrap(), root);
    let done = attempts[0].completion.as_ref().unwrap();
    assert!(done.stdout.bytes().is_empty() && done.stderr.bytes().is_empty());
    drop(saved);

    assert_eq!(f.json(&cmd), receipt);
    finish(&mut f.client(&Claude.generate(id)), "UNRESOLVED");
}

#[test]
fn only_a_fresh_subscription_check_can_release_the_prompt() {
    let f = setup(Claude, false);
    let root = f.root.path();
    let login = root.join("status-json");
    let approved = json!({
        "loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty",
        "subscriptionType": "pro", "storedClaudeAiLogin": true,
        "email": "private-marker", "configDirectory": root,
    });

    // Validate, preview and mismatched grants cannot trigger even a check.
    finish(
        &mut f.client("tho validate --project draft/tho.toml --environment claude.toml"),
        "",
    );
    finish(
        &mut f.client(&PLAN.replace("codex.toml", "claude.toml")),
        "",
    );
    finish(
        &mut f.client(&PREFLIGHT.replace("claude.toml", "codex.toml")),
        "matching",
    );
    finish(
        &mut f.client(
            &Claude
                .submit()
                .replace("--allow-provider claude", "--allow-codex"),
        ),
        "requires",
    );
    finish(
        &mut f.client(&PREFLIGHT.replace("claude", "codex")),
        "Codex has no built-in login check",
    );
    assert!(read_log(&f, "workers").is_empty());
    assert!(read_log(&f, "preflights").is_empty());
    finish(f.client(PREFLIGHT).env("USER", "private-marker"), "");
    assert_eq!(read_log(&f, "preflights"), ["status"]);
    assert!(!root.join(".tho").exists());

    let mut owner = f.serve("");
    let cases = denial_cases(&approved);

    for (n, (fault, bytes)) in cases.iter().enumerate() {
        fs::write(&login, bytes).unwrap();
        mode(&f, fault);
        assert_private_refusal(&f, n);
        assert_eq!(read_log(&f, "preflights").len(), 1 + 2 * (n + 1));
        assert!(read_log(&f, "workers").is_empty());
        assert!(read_log(&f, "receipts").is_empty());
        assert!(!root.join("prompt").exists());
    }

    f.calls(&[]);
    assert!(read_log(&f, "publications").is_empty());
    println!(
        "{} denied status cases in both paths, no generations or evaluator calls",
        cases.len()
    );

    // A settled denial releases the slot. A different run must check again.
    mode(&f, "normal");
    fs::write(login, approved.to_string()).unwrap();
    let receipt = f.json(&Claude.submit());
    let id = receipt["run_id"].as_str().unwrap();
    f.wait_state(id, "paused");
    assert_eq!(f.json(&Claude.submit()), receipt);
    assert_eq!(read_log(&f, "preflights").len(), 2 + 2 * cases.len());
    assert_eq!(read_log(&f, "workers"), ["-p"]);
    assert_eq!(read_log(&f, "receipts"), ["stdin"]);
    f.calls(&[]);
    owner.stop(&f);
}

fn interrupt_check(cancel: bool, during: bool) {
    let hold = if during {
        Hold::Provider {
            mode: "check-hold",
            marker: "status.ready",
        }
    } else {
        Hold::Owner("worker-preflight")
    };

    let (f, mut owner, receipt) = if cancel {
        hold.run(Claude)
    } else {
        hold.run_before_deadline(Claude)
    };

    let id = receipt["run_id"].as_str().unwrap();

    if cancel {
        finish(&mut f.client(&format!("tho cancel {id}")), "");
    } else {
        failures::await_deadline(&receipt);
    }

    if !during {
        owner.release();
    }

    let end = f.wait_state(id, if cancel { "cancelled" } else { "expired" });
    assert_eq!(end["cleanup"], "confirmed");
    assert_eq!(end["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert!(end["worker"]["candidate_sha256"].is_null());
    assert_eq!(read_log(&f, "preflights"), ["status"]);
    assert!(read_log(&f, "workers").is_empty());
    f.calls(&[]);
    owner.stop(&f);
}

#[test]
fn cancellation_and_expiry_during_or_after_login_prevent_generation() {
    for cancel in [true, false] {
        for during in [true, false] {
            interrupt_check(cancel, during);
        }
    }
}

#[test]
fn interruption_between_login_and_print_cannot_reuse_the_check() {
    for crash in [false, true] {
        let f = setup(Claude, false);
        let mut owner = f.serve("worker-preflight");
        let receipt = f.json(&Claude.submit());
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("worker-preflight");

        if crash {
            owner.crash();
            owner = f.serve("");
            let blocked = f.wait_state(id, "blocked");
            assert_eq!(blocked["cleanup"], "unconfirmed");
            finish(&mut f.client(&Claude.generate(id)), "cleanup unconfirmed");
            finish(
                &mut f.client(&Claude.submit().replace("--out result", "--out other")),
                "slot held",
            );
        } else {
            finish(&mut f.client(&format!("tho pause {id}")), "");
            owner.release();
            let stopped = f.wait_state(id, "worker_failed");
            assert_eq!(stopped["cleanup"], "confirmed");
            assert!(
                stopped["latest"]
                    .as_str()
                    .unwrap()
                    .contains("paused before generation")
            );
            finish(&mut f.client(&Claude.generate(id)), "UNRESOLVED");
        }

        assert_eq!(f.json(&Claude.submit()), receipt);
        assert_eq!(read_log(&f, "preflights"), ["status"]);
        assert!(read_log(&f, "workers").is_empty());
        assert!(!f.root.path().join("prompt").exists());
        f.calls(&[]);
        owner.stop(&f);
    }
}
