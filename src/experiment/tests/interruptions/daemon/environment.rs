//! The client selects operator settings. The owner only rechecks them.

use super::*;
use std::process::Output;

const SUBMIT: &str = "tho run ordered --out ../result --detach --json";

fn limits(seconds: u64) -> String {
    format!("version = 1\nmax_elapsed_seconds = {seconds}\n")
}

fn preview(draft: &Path, selected: &Selected) -> Value {
    let project = Some(draft.join("tho.toml"));
    let text = definition::preview(project, selected, "ordered", true).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// Submits while the owner waits, then lets `change` run before acceptance.
fn race(f: &Fixture, draft: &Path, owner: &mut Daemon, change: impl FnOnce()) -> Output {
    let client = f
        .client(SUBMIT)
        .current_dir(draft)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    owner.checkpoint("reserved");
    change();
    owner.release();
    client.wait_with_output().unwrap()
}

#[test]
fn a_default_changed_before_acceptance_is_refused() {
    let f = fixture();
    let draft = named::project(&f, false);
    let file = f.configure(&limits(270));
    let mut owner = f.serve("reserved");

    for (change, reason) in [
        (Some(limits(280)), "changed before acceptance"),
        (Some("not toml".into()), "environment.toml"),
        // The submitted path is binding. Its loss must not mean no limits.
        (None, "environment.toml"),
    ] {
        fs::write(&file, limits(270)).unwrap();
        let output = race(&f, &draft, &mut owner, || match &change {
            Some(settings) => fs::write(&file, settings).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        });
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
        assert_eq!(f.json("tho list --json"), json!([]));
        assert!(!f.database().exists() && !f.out.exists());
        f.calls(&[]);
    }

    owner.stop(&f);
}

#[test]
fn a_comment_added_before_acceptance_keeps_the_plan_and_records_the_new_source() {
    let f = fixture();
    let draft = named::project(&f, false);
    let file = f.configure(&limits(270));
    let reviewed = preview(&draft, &Selected::Home(file.clone()));
    let mut owner = f.serve("reserved");
    let edited = format!("# reviewed\n{}", limits(270));
    let output = race(&f, &draft, &mut owner, || {
        fs::write(&file, &edited).unwrap();
    });
    let receipt = status_json(output);
    assert_eq!(receipt["plan_id"], reviewed["plan_id"]);
    f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    let sources = &f.record()["plan"]["sources"];
    assert_eq!(
        sources["environment_sha256"],
        bundle::digest(edited.as_bytes())
    );
    assert_ne!(
        sources["environment_sha256"],
        reviewed["sources"]["environment_sha256"]
    );
    owner.stop(&f);
}

#[test]
fn a_running_owner_never_substitutes_its_own_default() {
    let f = fixture();
    let draft = named::project(&f, false);
    let mut owner = f.serve("reserved");
    // The client found no default. One that appears later was not reviewed.
    let output = race(&f, &draft, &mut owner, || {
        f.configure(&limits(270));
    });
    let receipt = status_json(output);
    let builtin = preview(&draft, &Selected::BuiltIn);
    assert_eq!(receipt["plan_id"], builtin["plan_id"]);
    f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    let record = f.record();
    assert_eq!(record["plan"]["effective"]["max_elapsed_seconds"], 300);
    assert!(record["plan"]["sources"]["environment_sha256"].is_null());
    owner.crash();

    // An explicit file wins over the default that is there now.
    let mut owner = f.serve("");
    let explicit = draft.join("operator.toml");
    fs::write(&explicit, limits(280)).unwrap();
    let submit = SUBMIT.replace("../result", "../explicit --environment operator.toml");
    let receipt = status_json(f.client(&submit).current_dir(&draft).output().unwrap());
    let chosen = preview(&draft, &Selected::Explicit(explicit));
    assert_eq!(receipt["plan_id"], chosen["plan_id"]);
    assert_eq!(chosen["effective"]["max_elapsed_seconds"], 280);
    f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    owner.stop(&f);
}

#[test]
fn an_explicit_file_bypasses_bad_settings_but_managed_work_still_needs_its_home() {
    let f = fixture();
    let draft = named::project(&f, false);
    let file = f.configure("not toml");
    let home = file.parent().unwrap();
    let mut owner = f.serve("");
    finish(f.client(SUBMIT).current_dir(&draft), "--environment FILE");

    let explicit = format!("{SUBMIT} --environment operator.toml");
    let receipt = status_json(f.client(&explicit).current_dir(&draft).output().unwrap());
    let id = receipt["run_id"].as_str().unwrap();
    f.wait_state(id, "finished");
    owner.stop(&f);

    fs::set_permissions(home, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(f.json("tho list --json")[0]["run_id"], id);
    let status = f.json(&format!("tho status {id} --json"));
    assert_eq!(status["service_health"], "offline");
    let other = explicit.replace("../result", "../other");
    finish(
        f.client(&other).current_dir(&draft),
        "original private home",
    );
    finish(
        &mut f.client(&format!("tho resume --trust-local {id}")),
        "original private home",
    );
    fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!f.root.path().join("other").exists());
    f.calls(&ALL);
}

#[test]
fn file_submissions_recovery_and_inspection_ignore_an_unusable_default() {
    let f = fixture();
    let draft = named::project(&f, false);
    fs::write(
        draft.join("source/legacy.json"),
        r#"{"candidate":"ordered.go","claim":"same contract"}"#,
    )
    .unwrap();
    let file = f.configure(&limits(270));
    let mut owner = f.serve("candidate");
    let receipt = status_json(f.client(SUBMIT).current_dir(&draft).output().unwrap());
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("candidate");
    owner.crash();
    fs::write(&file, "not toml").unwrap();
    finish(f.client(SUBMIT).current_dir(&draft), "environment.toml");

    for inspection in ["tho list --json", &format!("tho status {id} --json")] {
        f.json(inspection);
    }

    let mut owner = f.serve("");
    finish(&mut f.client(&format!("tho resume --trust-local {id}")), "");
    let view = f.wait_state(id, "finished");
    assert_eq!(view["plan_id"], receipt["plan_id"]);
    assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);

    for command in [
        "tho run draft/source/legacy.json --foreground --out local",
        "tho run draft/source/legacy.json --out managed --detach",
        "tho status local",
        "tho resume --trust-local local",
        "tho verify local",
        "tho verify result",
        "tho replay --trust-local result",
        "tho attach RUN",
    ] {
        finish(&mut f.client(&command.replace("RUN", id)), "");
    }

    for run in f.json("tho list --json").as_array().unwrap() {
        f.wait_state(run["run_id"].as_str().unwrap(), "finished");
    }

    owner.stop(&f);
}
