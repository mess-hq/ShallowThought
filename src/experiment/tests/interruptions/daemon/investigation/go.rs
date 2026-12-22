//! SIGKILL after selection, with real Go and an independent log of the
//! projected input and implementation that reached each check.

mod synthesis;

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

/// Makes the lab's default the client's, so submissions need no flag.
fn adopt(f: &Fixture, lab: &Path) -> Selected {
    let home = f.root.path().join(".tho");
    fs::rename(lab.join(".tho"), &home).unwrap();
    Selected::Home(home.join("environment.toml"))
}

fn recovered(control: &str, probe: &str, survivor: &str, research: bool) {
    let (script, checkpoint, flags) = if research {
        (
            "examples/research-follow-up/lab.py",
            "research-committed",
            "--allow-provider codex",
        )
    } else {
        ("examples/follow-up/prepare.py", "selected", "")
    };

    let f = Fixture::new();
    let lab = f.root.path().join("lab");
    let prepared = Command::new("python3")
        .args(["-B", script, control])
        .arg(&lab)
        .status()
        .unwrap();
    assert!(prepared.success());
    let draft = lab.join("project");
    let wrapper = lab.join("tools");

    let operator = if research {
        adopt(&f, &lab)
    } else {
        Selected::BuiltIn
    };

    let preview =
        definition::preview(Some(draft.join("tho.toml")), &operator, "quoting", true).unwrap();
    let plan: Value = serde_json::from_str(&preview).unwrap();
    let mut expected = expected(&plan, probe);

    if research {
        expected.insert(3, json!({"action":"research"}));
    }

    let prefix = expected.len() - 2;
    let mut owner = f.serve(checkpoint);
    let submit = format!(
        "tho run quoting --project lab/project/tho.toml --approve-plan {} {flags} --out result --detach --json",
        plan["plan_id"].as_str().unwrap()
    );
    let receipt = status_json(
        f.client(&submit)
            .env("PATH", tools(&wrapper))
            .output()
            .unwrap(),
    );
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint(checkpoint);
    let before = f.snapshot();
    assert_eq!(before["finding"]["selection"]["probe"], probe);
    assert_eq!(before["required"], "follow-up-baseline");
    assert!(before["outstanding"].is_null());
    assert_eq!(calls(&wrapper), expected[..prefix]);

    println!(
        "{control} before SIGKILL {receipt} request {} response {} choice {probe} calls {}",
        before["research"]["request_id"],
        before["research"]["completion"]["response_id"],
        json!(calls(&wrapper))
    );
    owner.crash();
    fs::remove_dir_all(&draft).unwrap();

    if research {
        check_turn(&before, &wrapper);
        fs::remove_file(wrapper.join("research-double")).unwrap();
        fs::remove_file(f.root.path().join(".tho/environment.toml")).unwrap();
    }

    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["finding"], before["finding"]);
    assert_eq!(offline["research"], before["research"]);
    assert_eq!(calls(&wrapper), expected[..prefix]);
    finish(
        f.client(&format!("tho resume --trust-local {id}"))
            .env("PATH", tools(&wrapper)),
        "",
    );
    let after = f.wait_state(id, "finished");

    check_resume(&receipt, &before, &after, survivor);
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

    check_copy(f, &wrapper, control, &after, expected);
}

fn check_turn(before: &Value, wrapper: &Path) {
    let input: Value =
        serde_json::from_slice(&fs::read(wrapper.join("stdin.json")).unwrap()).unwrap();
    assert_eq!(before["research"]["request"], input);
    assert_eq!(
        before["research"]["completion"]["response_id"],
        before["finding"]["selection"]["response_id"]
    );
}

fn check_resume(receipt: &Value, before: &Value, after: &Value, survivor: &str) {
    for key in ["run_id", "plan_id", "deadline_unix_ms"] {
        assert_eq!(after[key], receipt[key]);
    }

    assert_eq!(after["research"], before["research"]);
    assert_eq!(after["finding"]["proposal"], before["finding"]["proposal"]);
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
}

fn check_copy(f: Fixture, wrapper: &Path, control: &str, after: &Value, expected: Vec<Value>) {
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
    assert_eq!(verified["investigation"]["finding"], after["finding"]);
    assert_eq!(verified["investigation"]["research"], after["research"]);
    assert_eq!(verified["investigation"]["turns"], after["turns"]);
    assert_eq!(verified["investigation"]["synthesis"], after["synthesis"]);

    if verified["version"] == 9 {
        for flags in [vec![], vec!["--details"], vec!["--verbose"]] {
            let args = [&["verify", "saved"][..], &flags].concat();
            let first = execute(&args);
            assert_eq!(execute(&args), first);
        }
    }

    assert_eq!(calls(&logger), expected);
    let replay = execute(&["replay", "--trust-local", "saved"]);
    assert!(replay.contains("REPLAY AGREES") && replay.contains("REJECTED"));
    let repeats = after["completed"].as_array().unwrap().len();
    let mut all = expected.clone();
    all.extend(
        expected
            .into_iter()
            .filter(|call| call["action"] == "check" || call["action"] == "version"),
    );
    assert_eq!(calls(&logger), all);
    assert!(!away.join(".tho").exists());
    println!(
        "{control} original project and private state removed, verification 0 calls, replay +{repeats}\n{replay}"
    );
}

#[test]
#[ignore = "offline Go and Python 3.11+ qualification after building the release binary"]
fn follow_up_go() {
    recovered("wrong", "line-feed", "tab-only", false);
    recovered("replacement", "euro", "replacement-only", false);
}

#[test]
#[ignore = "offline Go, Python 3.11+ and an executable Codex double after a release build"]
fn research_go_owner_loss() {
    recovered("wrong", "line-feed", "only-0009", true);
    recovered("replacement", "euro", "only-fffd", true);
    recovered("both-long", "line-feed", "all-short", true);
}

#[test]
#[ignore = "offline Go, Python 3.11+ and an executable Codex double after a release build"]
fn cache_go_owner_loss_after_reopening() {
    let f = Fixture::new();
    let plan = cache_plan(&f, false);
    let draft = f.root.path().join("lab/project");
    let wrapper = f.root.path().join("lab/tools");
    let expected = cache_calls(&plan);
    let (mut owner, receipt) = start_cache(&f, &plan, "research-committed-3");
    let id = receipt["run_id"].as_str().unwrap();
    let before = f.snapshot();
    assert_eq!(
        before["finding"]["decisions"][2]["selection"]["probe"],
        "r6"
    );
    assert_eq!(before["required"], "reopen-baseline");
    assert!(before["outstanding"].is_null());
    assert_eq!(calls(&wrapper), expected[..10]);
    println!(
        "Cache before SIGKILL {receipt} committed r6. Calls {}",
        json!(calls(&wrapper))
    );
    owner.crash();
    fs::remove_dir_all(&draft).unwrap();
    fs::remove_file(wrapper.join("research-double")).unwrap();
    fs::remove_file(f.root.path().join(".tho/environment.toml")).unwrap();
    let offline = f.json(&format!("tho status {id} --json"));
    assert_eq!(offline["service_health"], "offline");
    assert_eq!(offline["finding"], before["finding"]);
    assert_eq!(offline["turns"], before["turns"]);
    assert_eq!(calls(&wrapper), expected[..10]);
    finish(
        f.client(&format!("tho resume --trust-local {id}"))
            .env("PATH", tools(&wrapper)),
        "",
    );
    let after = f.wait_state(id, "finished");

    for field in ["run_id", "plan_id", "deadline_unix_ms", "turns"] {
        assert_eq!(after[field], before[field]);
    }

    assert_eq!(
        after["finding"]["decisions"],
        before["finding"]["decisions"]
    );
    assert_eq!(after["finding"]["survivors"], json!(["oldest"]));
    assert_eq!(after["result"], "rejected");
    assert_eq!(calls(&wrapper), expected);
    assert_eq!(
        fs::read_to_string(f.root.path().join("publications")).unwrap(),
        "published\n"
    );
    finish(&mut f.client("tho daemon stop"), "");
    println!(
        "Cache recovered with original deadline {}, project and worker removed, +2 Go and +0 worker. Calls {}",
        after["deadline_unix_ms"],
        json!(calls(&wrapper))
    );
    check_copy(f, &wrapper, "planted", &after, expected);
}

fn cache_plan(f: &Fixture, synthesis: bool) -> Value {
    let lab = f.root.path().join("lab");
    let mut prepare = Command::new("python3");
    prepare
        .args(["-B", "examples/cache-challenge/lab.py", "planted"])
        .arg(&lab);

    if synthesis {
        prepare.arg("--synthesis");
    }

    let prepared = prepare.status().unwrap();
    assert!(prepared.success());
    let draft = lab.join("project");
    let preview =
        definition::preview(Some(draft.join("tho.toml")), &adopt(f, &lab), "cache", true).unwrap();
    serde_json::from_str(&preview).unwrap()
}

fn start_cache(f: &Fixture, plan: &Value, checkpoint: &str) -> (Daemon, Value) {
    let wrapper = f.root.path().join("lab/tools");
    let mut owner = f.serve(checkpoint);
    let submit = format!(
        "tho run cache --project lab/project/tho.toml --approve-plan {} --allow-provider codex --out result --detach --json",
        plan["plan_id"].as_str().unwrap()
    );
    let receipt = status_json(
        f.client(&submit)
            .env("PATH", tools(&wrapper))
            .output()
            .unwrap(),
    );
    owner.checkpoint(checkpoint);
    (owner, receipt)
}

fn cache_calls(plan: &Value) -> Vec<Value> {
    let mut expected = vec![json!({"action":"version"})];

    for (name, stage) in [
        ("incident", "propose"),
        ("r5", "challenge"),
        ("r4", "reopen"),
        ("r6", ""),
    ] {
        let case = plan["probes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap();

        for role in ["baseline", "candidate"] {
            expected.push(json!({"action":"check","probe":name,"input":case["input"],
                "implementation_sha256":plan["input_sha256"][role]}));
        }

        if !stage.is_empty() {
            expected.push(json!({"action":"research","stage":stage}));
        }
    }

    expected
}
