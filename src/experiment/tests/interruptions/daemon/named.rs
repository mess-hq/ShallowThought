//! Exercise the same owner, checkpoint and commands with controlled output
//! and, on explicit opt-in, the real Go evaluator. The log is independent of
//! the daemon, database, and authoring tree.

use super::*;

const SUBMIT_NAMED: &str =
    "tho run ordered --environment operator.toml --out ../result --detach --json";

fn project(f: &Fixture, go: bool) -> PathBuf {
    let draft = f.root.path().join("draft");
    fs::create_dir(&draft).unwrap();
    if !go {
        fs::rename(f.root.path().join("source"), draft.join("source")).unwrap();
        fs::write(draft.join("source/ordered.go"), "optimized").unwrap();
        fs::write(draft.join("source/sorted.go"), "sorted").unwrap();
    }
    definition::init(&draft).unwrap();
    draft
}

fn edit(dir: &Path) {
    for (file, old, new) in [
        ("tho.toml", "name = \"dedup\"", "name = \"edited\""),
        ("ordered.toml", "ordered.go", "sorted.go"),
        ("ordered.toml", "240", "180"),
        ("dedup.toml", "contract.json", "edited.json"),
        ("operator.toml", "270", "210"),
    ] {
        let path = dir.join(file);
        let before = fs::read_to_string(&path).unwrap();
        let after = before.replace(old, new);
        assert_ne!(before, after);
        fs::write(path, after).unwrap();
    }
    let contract = fs::read_to_string(dir.join("source/contract.json")).unwrap();
    fs::write(dir.join("source/edited.json"), format!("{contract}\n")).unwrap();
}

fn preview(dir: &Path) -> Value {
    let text = definition::preview(
        Some(dir.join("tho.toml")),
        Some(dir.join("operator.toml")),
        "ordered",
        true,
    )
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn preview_preserves_the_plan_encoding_and_hashes_the_selected_bytes() {
    let f = fixture();
    let draft = project(&f, false);
    let text = definition::preview(
        Some(draft.join("tho.toml")),
        Some(draft.join("operator.toml")),
        "ordered",
        true,
    )
    .unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let effective: plan::Effective = serde_json::from_value(value["effective"].clone()).unwrap();
    let encoded = serde_json::to_string_pretty(&effective)
        .unwrap()
        .replace('\n', "\n  ");
    assert!(text.contains(&encoded), "{text}");
    let bytes = serde_json::to_vec(&("tho.plan.v1", effective, &value["input_sha256"])).unwrap();
    assert_eq!(bundle::digest(&bytes), value["plan_id"]);
    for (role, file) in [
        ("project", "tho.toml"),
        ("campaign", "ordered.toml"),
        ("environment", "operator.toml"),
        ("evaluator", "dedup.toml"),
    ] {
        assert_eq!(
            bundle::digest(&fs::read(draft.join(file)).unwrap()),
            value["sources"][format!("{role}_sha256")]
        );
    }
}

fn same_run(receipt: &Value, snapshot: &Value) {
    for key in ["run_id", "deadline_unix_ms", "plan_id"] {
        assert!(!receipt[key].is_null());
        assert_eq!(receipt[key], snapshot[key]);
    }
}

fn copy_bundle(out: &Path, destination: &Path, plan: &Value, verdict: &str) {
    let bytes = fs::read(out.join("record.json")).unwrap();
    let record: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(record["version"], 2);
    assert_eq!(record["verdict"], verdict);
    assert_eq!(record["input_sha256"], plan["input_sha256"]);
    assert_eq!(
        record["deadline_seconds"],
        plan["effective"]["budget_seconds"]
    );
    for key in ["plan_id", "effective", "sources"] {
        assert_eq!(record["plan"][key], plan[key]);
    }
    fs::create_dir(destination).unwrap();
    for entry in fs::read_dir(out).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
    }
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

fn exercise(go: bool) {
    let f = if go { Fixture::new() } else { fixture() };
    let root = f.root.path();
    let draft = project(&f, go);
    let away = root.join("elsewhere");
    fs::create_dir(&away).unwrap();
    let path = search_path(root, go);
    let submit = |args: &str| {
        status_json(
            f.client(args)
                .current_dir(&draft)
                .env("PATH", &path)
                .output()
                .unwrap(),
        )
    };

    let mut owner = f.serve("candidate");
    let original = preview(&draft);
    let receipt = submit(SUBMIT_NAMED);
    let id = receipt["run_id"].as_str().unwrap();
    assert_eq!(receipt["plan_id"], original["plan_id"]);
    owner.checkpoint("candidate");
    finish(&mut f.client(&format!("tho pause {id}")), "");
    owner.release();
    let paused = f.wait_state(id, "paused");
    same_run(&receipt, &paused);
    assert_eq!(paused["completed"].as_array().unwrap().len(), 3);
    assert!(paused["outstanding"].is_null());
    assert_eq!(
        paused["elapsed_ms"].as_u64().unwrap() + paused["remaining_ms"].as_u64().unwrap(),
        240_000
    );
    f.calls(&ALL[..3]);
    println!("Paused {receipt}, calls {:?}", &ALL[..3]);

    edit(&draft);
    let archived = root.join("archived");
    fs::rename(&draft, &archived).unwrap();
    owner.crash();
    let offline = status_json(
        f.client(&format!("tho status {id} --json"))
            .current_dir(&away)
            .output()
            .unwrap(),
    );
    assert_eq!(offline["service_health"], "offline");
    same_run(&receipt, &offline);
    assert_eq!(offline["completed"], paused["completed"]);
    finish(
        f.client(&format!("tho resume {id}")).current_dir(&away),
        "--trust-local",
    );
    f.calls(&ALL[..3]);
    finish(
        f.client(&format!("tho resume --trust-local {id}"))
            .env("PATH", &path)
            .current_dir(&away),
        "",
    );
    let recovered = f.wait_state(id, "finished");
    same_run(&receipt, &recovered);
    assert_eq!(
        &recovered["completed"].as_array().unwrap()[..3],
        paused["completed"].as_array().unwrap()
    );
    assert_eq!(recovered["result"], "passed");
    f.calls(&ALL);
    println!("Recovered {receipt}, passed, calls {ALL:?}");

    fs::rename(archived, &draft).unwrap();
    let revised = preview(&draft);
    assert_ne!(revised["plan_id"], original["plan_id"]);
    for role in ["project", "campaign", "evaluator", "environment"] {
        let key = format!("{role}_sha256");
        assert_ne!(original["sources"][&key], revised["sources"][&key]);
    }
    let fresh = submit(&SUBMIT_NAMED.replace("../result", "../edited"));
    assert_eq!(fresh["plan_id"], revised["plan_id"]);
    assert_ne!(fresh["run_id"], receipt["run_id"]);
    let rejected = f.wait_state(fresh["run_id"].as_str().unwrap(), "finished");
    same_run(&fresh, &rejected);
    assert_eq!(rejected["result"], "rejected");
    assert_eq!(rejected["completed"].as_array().unwrap().len(), 3);
    f.calls(&[&ALL[..], &ALL[..3]].concat());
    println!(
        "Fresh {fresh}, rejected, calls {:?}, zero timings before replay",
        &ALL[..3]
    );
    finish(&mut f.client("tho daemon stop"), "");

    let copy = tempdir().unwrap();
    let dest = copy.path();
    copy_bundle(&f.out, &dest.join("original"), &original, "passed");
    copy_bundle(
        &root.join("edited"),
        &dest.join("edited"),
        &revised,
        "rejected",
    );
    drop(f);
    let path = search_path(dest, go);
    if go {
        fs::copy("target/release/tho", dest.join("tho")).unwrap();
    }
    let replay = |name: &str| {
        let mut cmd = if go {
            let mut cmd = Command::new(dest.join("tho"));
            cmd.current_dir(dest)
                .env_clear()
                .args(["replay", "--trust-local", name]);
            cmd
        } else {
            let mut cmd = command(dest, "cli");
            cmd.env("THO_TEST_ARGS", format!("tho replay --trust-local {name}"));
            cmd
        };
        cmd.env("PATH", &path).env("HOME", dest).output().unwrap()
    };
    for (name, expected) in [("original", "PASSED"), ("edited", "REJECTED")] {
        let output = replay(name);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            text.contains("REPLAY AGREES") && text.contains(expected),
            "{text}"
        );
        println!("{name} {text}");
    }
    let calls = || fs::read_to_string(dest.join("calls")).unwrap();
    assert_eq!(calls().lines().collect::<Vec<_>>(), ALL[..3].repeat(2));
    fs::write(dest.join("original/candidate"), "damaged").unwrap();
    let damaged = replay("original");
    assert_eq!(damaged.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&damaged.stderr).contains("candidate checksum mismatch"));
    assert_eq!(calls().lines().collect::<Vec<_>>(), ALL[..3].repeat(2));
    println!("Corrupt candidate refused, zero additional calls");
}

#[test]
fn paused_named_investigation_recovers_without_authoring_files() {
    exercise(false);
}

#[test]
#[ignore = "explicit real Go qualification after a release build"]
fn named_go() {
    exercise(true);
}

#[test]
fn a_changed_plan_between_client_and_owner_cannot_be_acknowledged() {
    let f = fixture();
    let draft = project(&f, false);
    let mut owner = f.serve("reserved");
    for (name, update) in [
        ("operator.toml", "version=1\nmax_elapsed_seconds=280"),
        ("source/ordered.go", "sorted"),
    ] {
        let client = f
            .client(SUBMIT_NAMED)
            .current_dir(&draft)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        owner.checkpoint("reserved");
        fs::write(draft.join(name), update).unwrap();
        owner.release();
        let output = client.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("changed before acceptance"),
            "{output:?}"
        );
        assert_eq!(f.json("tho list --json"), json!([]));
        assert!(!f.database().exists() && !f.out.exists());
        f.calls(&[]);
    }
    owner.stop(&f);
}

#[test]
fn receipt_survives_lost_reply_and_comment_edits_but_not_effective_changes() {
    let f = fixture();
    let draft = project(&f, false);
    let mut owner = f.configured("", &[("THO_TEST_LOSE_REPLY", "1")]);
    let submit = || status_json(f.client(SUBMIT_NAMED).current_dir(&draft).output().unwrap());
    let first = submit();
    let id = first["run_id"].as_str().unwrap();
    same_run(&first, &f.wait_state(id, "finished"));
    let path = draft.join("operator.toml");
    fs::write(
        &path,
        "# More context\nversion=1\nmax_elapsed_seconds=270\n",
    )
    .unwrap();
    assert_eq!(first, submit());
    fs::write(path, "version=1\nmax_elapsed_seconds=280\n").unwrap();
    finish(
        f.client(SUBMIT_NAMED).current_dir(&draft),
        "conflicting submission",
    );
    f.calls(&ALL);
    owner.stop(&f);
    same_run(&first, &f.json(&format!("tho status {id} --json")));
}

#[test]
fn foreground_detached_and_legacy_share_verdicts_and_steps() {
    for (name, verdict, calls) in [
        ("ordered", "passed", &ALL[..]),
        ("sorted", "rejected", &ALL[..3]),
    ] {
        let f = fixture();
        let draft = project(&f, false);
        // The legacy file lives beside the contract, not the project file.
        let legacy = format!(r#"{{"candidate":"{name}.go","claim":"same contract"}}"#);
        fs::write(draft.join("source/legacy"), &legacy).unwrap();
        let local = |args: &str| finish(f.client(args).current_dir(draft.join("source")), "");
        local("tho run legacy --out ../../legacy");
        local(&format!("tho run {name} --foreground --out ../../local"));
        assert!(!f.root.path().join(".tho").exists());
        let receipt = f.json(&format!(
            "tho run {name} --project draft/tho.toml --detach --json --out result"
        ));
        let view = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
        same_run(&receipt, &view);
        let foreground = f.json("tho status local --json");
        assert_eq!(foreground["plan_id"], view["plan_id"]);
        assert_eq!(foreground["result"], verdict);
        assert_eq!(view["result"], verdict);
        let expected = f.record();
        for destination in ["local", "legacy"] {
            let bytes = fs::read(f.root.path().join(destination).join("record.json")).unwrap();
            let record: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(record["verdict"], verdict);
            for (a, b) in record["attempts"]
                .as_array()
                .unwrap()
                .iter()
                .zip(expected["attempts"].as_array().unwrap())
            {
                for field in [
                    "step",
                    "command",
                    "status",
                    "stdout_sha256",
                    "stderr_sha256",
                ] {
                    assert_eq!(a[field], b[field]);
                }
            }
            if destination == "legacy" {
                assert_eq!(record["version"], 1);
                assert_eq!(record["deadline_seconds"], 300);
                assert!(record.get("plan").is_none());
                assert_eq!(
                    fs::read_to_string(f.root.path().join("legacy/submission.json")).unwrap(),
                    legacy
                );
            } else {
                assert_eq!(record["plan"], expected["plan"]);
            }
        }
        f.calls(&calls.repeat(3));
        finish(&mut f.client("tho daemon stop"), "");
    }
}

#[test]
fn integrity_checks_bind_the_plan_to_frozen_inputs_and_the_accepted_budget() {
    let f = fixture();
    let draft = project(&f, false);
    let run = SUBMIT_NAMED.replace("--detach --json", "--foreground");
    let mut cmd = f.client(&run);
    cmd.current_dir(&draft);
    kill(pause(&mut cmd, "candidate"));
    // Exercise the definition checks even with a valid journal checksum.
    let mut saved = Store::open(&f.out, false).unwrap();
    saved.journal.plan.as_mut().unwrap().effective.campaign = "other".into();
    saved.save().unwrap();
    drop(saved);
    finish(
        &mut f.client("tho resume --trust-local result"),
        "frozen plan",
    );
    f.calls(&ALL[..3]);
}

#[test]
fn a_named_journal_cannot_be_recovered_under_the_legacy_schema() {
    let f = fixture();
    let draft = project(&f, false);
    let run = SUBMIT_NAMED.replace("--detach --json", "--foreground");
    let mut cmd = f.client(&run);
    cmd.current_dir(&draft);
    kill(pause(&mut cmd, "candidate"));
    // An older owner accepts only schema 1. A named run must never appear
    // there, or it could recover with the legacy budget and no plan.
    Connection::open(f.database())
        .unwrap()
        .execute_batch("PRAGMA user_version=1")
        .unwrap();
    finish(
        &mut f.client("tho resume --trust-local result"),
        "unsupported recovery schema 1 for this frozen definition",
    );
    assert!(!f.out.exists());
    f.calls(&ALL[..3]);
}

#[test]
fn copied_record_cannot_substitute_another_plan_under_a_new_checksum() {
    let f = fixture();
    let draft = project(&f, false);
    let run = SUBMIT_NAMED.replace("--detach --json", "--foreground");
    finish(f.client(&run).current_dir(&draft), "");
    f.calls(&ALL);
    let record = f.record();
    for (path, value, expected) in [
        ("/plan/plan_id", json!("wrong"), "frozen plan"),
        (
            "/plan/effective/submission/claim",
            json!("other"),
            "frozen plan",
        ),
        ("/plan/effective/budget_seconds", json!(300), "frozen plan"),
        ("/plan/sources/project_sha256", json!("bad"), "frozen plan"),
        (
            "/plan/sources/campaign_budget_seconds",
            json!(120),
            "frozen plan",
        ),
        ("/deadline_seconds", json!(300), "deadline"),
        ("/version", json!(1), "unsupported"),
        ("/plan", Value::Null, "unsupported"),
    ] {
        let mut changed = record.clone();
        *changed.pointer_mut(path).unwrap() = value;
        f.replace_record(&changed);
        assert!(refuse_before_execution(&f.out).contains(expected), "{path}");
    }
}

#[test]
fn a_new_run_reads_current_bytes_even_under_the_same_candidate_filename() {
    let f = fixture();
    let draft = project(&f, false);
    let plan = preview(&draft);
    fs::write(draft.join("source/ordered.go"), "sorted").unwrap();
    let run = SUBMIT_NAMED.replace("--detach --json", "--foreground");
    finish(f.client(&run).current_dir(&draft), "");
    let record = f.record();
    assert_ne!(plan["plan_id"], record["plan"]["plan_id"]);
    assert_eq!(plan["sources"], record["plan"]["sources"]);
    assert_eq!(plan["effective"], record["plan"]["effective"]);
    for (role, hash) in plan["input_sha256"].as_object().unwrap() {
        assert_eq!(hash != &record["input_sha256"][role], role == "candidate");
    }
    assert_eq!(record["verdict"], "rejected");
    f.calls(&ALL[..3]);
}

#[test]
fn a_matching_extensionless_file_requires_an_explicit_selection() {
    let f = fixture();
    let draft = project(&f, false);
    let source = draft.join("source");
    let legacy = r#"{"candidate":"sorted.go","claim":"literal"}"#;
    fs::write(source.join("ordered"), legacy).unwrap();
    let ambiguous = f
        .client("tho run ordered --out ../../result --detach")
        .current_dir(&source)
        .output()
        .unwrap();
    // Choosing an interpretation is a usage decision, not a runtime failure.
    assert_eq!(ambiguous.status.code(), Some(2), "{ambiguous:?}");
    let message = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(
        message.contains("ambiguous submission") && message.contains("./ordered"),
        "{message}"
    );
    f.calls(&[]);
    assert!(!f.root.path().join(".tho").exists());
    finish(
        f.client("tho run ./ordered --out ../../literal")
            .current_dir(&source),
        "",
    );
    finish(
        f.client("tho run ordered --project ../tho.toml --out ../../result")
            .current_dir(&source),
        "",
    );
    // Operator limits apply only to campaigns, so they settle the choice.
    finish(
        f.client("tho run ordered --environment ../operator.toml --out ../../limited")
            .current_dir(&source),
        "",
    );
    let legacy_view = f.json("tho status literal --json");
    assert!(legacy_view.get("plan_id").is_none());
    assert_eq!(legacy_view["result"], "rejected");
    assert_eq!(f.snapshot()["result"], "passed");
    let limited = f.json("tho status limited --json");
    assert_eq!(limited["plan_id"], preview(&draft)["plan_id"]);
    assert_ne!(limited["plan_id"], f.snapshot()["plan_id"]);
    assert_eq!(limited["result"], "passed");
    f.calls(&[&ALL[..3], &ALL[..], &ALL[..]].concat());
}
