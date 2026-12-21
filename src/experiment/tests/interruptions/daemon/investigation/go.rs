//! SIGKILL after selection, with real Go and an independent log of the
//! projected input and implementation that reached each check.

use super::*;

fn tools(dir: &Path) -> std::ffi::OsString {
    std::env::join_paths([dir, &dir.join("local")]).unwrap()
}

fn calls(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("calls.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn expected(plan: &Value, probe: &str) -> Vec<Value> {
    let mut log = vec![json!({"action": "version"})];

    for name in ["combined", probe] {
        let case = plan["probes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();

        for role in ["baseline", "candidate"] {
            log.push(json!({
                "action": "check",
                "implementation_sha256": plan["input_sha256"][role],
                "input": case["input"],
                "probe": name,
            }));
        }
    }

    log
}

fn recovered(control: &str, probe: &str, survivor: &str) {
    let f = Fixture::new();
    let lab = f.root.path().join("lab");
    let prepared = Command::new("python3")
        .args(["-B", "examples/follow-up/prepare.py", control])
        .arg(&lab)
        .status()
        .unwrap();
    assert!(prepared.success());
    let draft = lab.join("project");
    let wrapper = lab.join("tools");
    let preview = definition::preview(Some(draft.join("tho.toml")), None, "quoting", true).unwrap();
    let plan: Value = serde_json::from_str(&preview).unwrap();
    let expected = expected(&plan, probe);
    let mut owner = f.serve("selected");
    let submit = format!(
        "tho run quoting --project lab/project/tho.toml --approve-plan {} --out result --detach --json",
        plan["plan_id"].as_str().unwrap()
    );
    let receipt = status_json(
        f.client(&submit)
            .env("PATH", tools(&wrapper))
            .output()
            .unwrap(),
    );
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("selected");
    let before = f.snapshot();
    assert_eq!(before["finding"]["selection"]["probe"], probe);
    assert_eq!(before["required"], "follow-up-baseline");
    assert!(before["outstanding"].is_null());
    assert_eq!(calls(&wrapper), expected[..3]);
    println!("{control} before SIGKILL {receipt} {}", before["finding"]);
    owner.crash();
    fs::remove_dir_all(&draft).unwrap();

    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["finding"], before["finding"]);
    assert_eq!(calls(&wrapper), expected[..3]);
    finish(
        f.client(&format!("tho resume --trust-local {id}"))
            .env("PATH", tools(&wrapper)),
        "",
    );
    let after = f.wait_state(id, "finished");

    for key in ["run_id", "plan_id", "deadline_unix_ms"] {
        assert_eq!(after[key], receipt[key]);
    }

    assert_eq!(
        after["finding"]["selection"],
        before["finding"]["selection"]
    );
    assert_eq!(
        after["finding"]["observations"][0],
        before["finding"]["observations"][0]
    );
    assert_eq!(
        &after["completed"].as_array().unwrap()[..3],
        before["completed"].as_array().unwrap()
    );
    assert_eq!(after["finding"]["survivors"], json!([survivor]));
    assert_eq!(after["result"], "rejected");
    assert_eq!(after["completed"].as_array().unwrap().len(), 5);
    assert_eq!(calls(&wrapper), expected);
    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
    finish(&mut f.client("tho daemon stop"), "");
    println!(
        "{control} recovered {receipt} attempts {} calls {}",
        after["completed"],
        json!(calls(&wrapper))
    );

    check_copy(f, &wrapper, control, &after["finding"], expected);
}

fn check_copy(f: Fixture, wrapper: &Path, control: &str, finding: &Value, expected: Vec<Value>) {
    let tmp = tempdir().unwrap();
    let away = tmp.path();
    let bundle = away.join("saved");
    copy_files(&f.out, &bundle);
    let logger = away.join("tools");
    fs::rename(wrapper, &logger).unwrap();
    fs::copy("target/release/tho", away.join("tho")).unwrap();
    drop(f);

    let execute = |args: &[&str]| {
        let output = Command::new(away.join("tho"))
            .current_dir(away)
            .env_clear()
            .env("HOME", away)
            .env("PATH", tools(&logger))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let verified: Value = serde_json::from_str(&execute(&["verify", "saved", "--json"])).unwrap();
    assert_eq!(verified["investigation"]["finding"], *finding);
    assert_eq!(calls(&logger), expected);
    let replay = execute(&["replay", "--trust-local", "saved"]);
    assert!(replay.contains("REPLAY AGREES") && replay.contains("REJECTED"));
    assert_eq!(calls(&logger), [expected.clone(), expected].concat());
    assert!(!away.join(".tho").exists());
    println!(
        "{control} original project and private state removed, verification 0 calls, replay +5\n{replay}"
    );
}

#[test]
#[ignore = "offline Go and Python 3.11+ qualification after building the release binary"]
fn follow_up_go() {
    recovered("wrong", "line-feed", "tab-only");
    recovered("replacement", "euro", "replacement-only");
}
