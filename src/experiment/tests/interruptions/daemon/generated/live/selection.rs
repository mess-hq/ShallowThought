use super::*;

#[test]
fn offline_selection_never_launches_and_binds_the_operator_settings() {
    let f = setup(Codex, false);
    let root = f.root.path();
    let file = root.join("codex.toml");
    let selected = fs::read_to_string(&file).unwrap();
    let preview = || {
        let output = f.client(&format!("{PLAN} --json")).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let data = String::from_utf8(output.stdout).unwrap();
        no_leaks(&data, root);
        serde_json::from_str::<Value>(&data[data.find('{').unwrap()..]).unwrap()
    };
    finish(
        &mut f.client("tho validate --project draft/tho.toml --environment codex.toml"),
        "",
    );
    let p = preview();
    let task = &p["effective"]["assignment"];
    assert_eq!(task["runtime"], "codex");
    assert_eq!(task["max_attempts"], 1);
    assert_eq!(task["codex"]["sandbox"], "read-only");
    assert_eq!(task["codex"]["model"], "test-model");
    assert_eq!(task["output"], "candidate.go");
    assert_eq!(p["effective"]["evaluator"], "dedup");
    assert_eq!(p["effective"]["budget_seconds"], 240);
    assert!(
        p["authorization"]["generation"]
            .as_str()
            .unwrap()
            .contains("--allow-codex")
    );
    assert!(
        p["authorization"]["evaluation"]
            .as_str()
            .unwrap()
            .contains("--candidate-sha256")
    );
    let text = String::from_utf8(f.client(PLAN).output().unwrap().stdout).unwrap();

    for field in [
        "codex",
        "test-model",
        "read-only",
        "candidate.go",
        "dedup",
        "240 s",
        "--allow-codex",
        "--candidate-sha256",
    ] {
        assert!(text.contains(field), "{text}");
    }

    finish(
        &mut f.client(&SUBMIT.replace(" --allow-codex", "")),
        "--allow-codex",
    );
    finish(
        &mut f.client(&SUBMIT.replace("codex.toml", "ordered.toml")),
        "Codex environment",
    );
    assert!(read_log(&f, "workers").is_empty());
    fs::remove_file(root.join("fixture-cli")).unwrap();
    assert_eq!(preview(), p);
    fs::write(&file, format!("{selected}\n# normal whitespace\n")).unwrap();
    assert_eq!(preview()["plan_id"], p["plan_id"]);

    for (from, to) in [
        ("test-model", "different-model"),
        ("fixture-cli", "missing-cli"),
        ("0.179.0", "0.180.0"),
    ] {
        fs::write(&file, selected.replace(from, to)).unwrap();
        assert_ne!(preview()["plan_id"], p["plan_id"]);
    }

    for invalid in [
        selected.replace("read-only", "workspace-write"),
        selected.replace("test-model", "--a-flag"),
        selected.replace("0.179.0", "unverified"),
        selected.replace("codex\"", "scripted-ordered\""),
        selected.replace("fixture-cli", "./command"),
        selected.replace("fixture-cli", "codex exec"),
        format!("{selected}\nargs = ['--cloud']"),
        "version=1\nworker='codex'".into(),
    ] {
        fs::write(&file, invalid).unwrap();
        finish(&mut f.client(PLAN), "codex.toml");
    }

    fs::write(&file, &selected).unwrap();
    let campaign = root.join("draft/propose.toml");
    let original = fs::read_to_string(&campaign).unwrap();

    for field in [
        "worker='codex'",
        "executable='codex'",
        "allow_codex=true",
        "model='other'",
        "sandbox='workspace-write'",
    ] {
        fs::write(&campaign, format!("{field}\n{original}")).unwrap();
        finish(&mut f.client(SUBMIT), "unknown field");
    }

    assert!(!root.join(".tho").exists() && !f.database().exists());
    f.calls(&[]);
}

#[test]
fn a_default_selects_a_worker_but_only_a_matching_grant_starts_generation() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let settings = fs::read_to_string(f.root.path().join(format!("{}.toml", cli.name())));
        let settings = settings.unwrap();
        let file = f.configure(&settings);
        let submit = cli
            .submit()
            .replace(&format!("--environment {}.toml ", cli.name()), "");
        let generate = |id: &str| format!("tho resume {} {id}", cli.grant());
        let other = if cli == Claude { Codex } else { Claude };
        let mut owner = f.serve("dispatch");
        finish(
            &mut f.client(&submit.replace(&cli.grant(), "")),
            "requires explicit",
        );
        finish(
            &mut f.client(&submit.replace(&cli.grant(), &other.grant())),
            "requires a matching",
        );
        let client = f.client(&submit).stdout(Stdio::piped()).spawn().unwrap();
        owner.checkpoint("dispatch");
        owner.crash();
        let receipt = status_json(client.wait_with_output().unwrap());
        let id = receipt["run_id"].as_str().unwrap();
        owner = f.serve("");
        fs::write(&file, settings.replace(cli.model(), "claude-opus-4-6")).unwrap();
        finish(&mut f.client(&generate(id)), "matching");
        fs::remove_file(&file).unwrap();
        finish(&mut f.client(&generate(id)), "no environment selects");
        assert!(read_log(&f, "workers").is_empty());
        f.configure(&settings);
        finish(&mut f.client(&generate(id)), "");
        // Generation stops for review. It never grants local execution.
        let view = f.wait_state(id, "paused");
        assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
        no_leaks(&view["worker"].to_string(), f.root.path());
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        f.calls(&[]);
        fs::write(&file, "not toml").unwrap();
        let sha = view["worker"]["candidate_sha256"].as_str().unwrap();
        finish(&mut f.client(&trust(id, sha)), "");
        assert_eq!(f.wait_state(id, "finished")["result"], "passed");
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        owner.stop(&f);
    }
}

#[test]
fn missing_selected_executable_never_falls_back_to_path() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let root = f.root.path();
        fs::rename(root.join("fixture-cli"), root.join(cli.name())).unwrap();
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        let view = f.wait_state(id, "worker_failed");

        if cli == Claude {
            assert!(
                view["latest"]
                    .as_str()
                    .unwrap()
                    .contains("subscription authentication unconfirmed")
            );
        } else {
            assert_eq!(view["latest"], "worker could not start");
        }

        assert!(view["worker"]["candidate_sha256"].is_null());
        assert_eq!(view["worker"]["attempts"].as_array().unwrap().len(), 1);
        no_leaks(&view["worker"].to_string(), root);
        assert_eq!(f.json(&cli.submit()), receipt);
        assert!(read_log(&f, "workers").is_empty());
        f.calls(&[]);
        owner.stop(&f);
    }
}

#[test]
fn claude_preview_is_offline_and_only_the_operator_can_select_a_worker() {
    let f = setup(Claude, false);
    let root = f.root.path();
    let file = root.join("claude.toml");
    let selected = fs::read_to_string(&file).unwrap();
    let plan = PLAN.replace("codex.toml", "claude.toml");
    let preview = || {
        let out = f
            .client(&format!("{plan} --json"))
            .env_remove("HOME")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        no_leaks(&text, root);
        serde_json::from_str::<Value>(&text[text.find('{').unwrap()..]).unwrap()
    };
    fs::remove_file(root.join("fixture-cli")).unwrap();
    finish(
        f.client("tho validate --project draft/tho.toml --environment claude.toml")
            .env_remove("HOME"),
        "",
    );
    let initial = preview();
    let task = &initial["effective"]["assignment"];
    assert_eq!(task["runtime"], "claude");
    assert!(task.get("codex").is_none());
    assert_eq!(task["provider"]["model"], MODEL);
    assert_eq!(task["provider"]["policy"], "restricted-print-v2");
    assert_eq!(task["max_attempts"], 1);
    assert_eq!(initial["authorization"]["login_checked"], false);
    assert!(initial["authorization"]["observed_model"].is_null());
    assert!(
        initial["authorization"]["generation"]
            .as_str()
            .unwrap()
            .contains("--allow-provider claude")
    );
    assert!(
        initial["authorization"]["evaluation"]
            .as_str()
            .unwrap()
            .contains("--candidate-sha256")
    );
    assert_eq!(initial["effective"]["budget_seconds"], 240);
    let text = String::from_utf8(f.client(&plan).output().unwrap().stdout).unwrap();

    for item in [
        "claude",
        MODEL,
        "2.1.353",
        "restricted",
        "subscription check",
        "pinned baseline",
        "240 s",
        "--allow-provider claude",
        "--candidate-sha256",
        "review and evaluation",
    ] {
        assert!(text.contains(item), "{text}");
    }

    for other in [
        selected.replace(MODEL, "claude-opus-4-6"),
        selected.replace("fixture-cli", "another-cli"),
        selected.replace("2.1.353", "2.1.354"),
        format!("max_elapsed_seconds=270\n{selected}"),
    ] {
        fs::write(&file, other).unwrap();
        assert_ne!(preview()["plan_id"], initial["plan_id"]);
    }

    for other in [
        selected.replace(MODEL, "sonnet"),
        selected.replace(MODEL, "claude-sonnet-latest"),
        selected.replace("fixture-cli", "./worker"),
        selected.replace("2.1.353", "2.1.200"),
        selected.replace("2.1.353", "unknown"),
        selected.replace("fixture-cli", "claude -p"),
        selected.replace("[providers.claude]", "[providers.codex]"),
        selected.replace("\"claude\"", "\"codex\""),
        format!("{selected}\nargs=['--tools','default']"),
        format!("{selected}\n[codex]\nmodel='other'"),
        format!("{selected}\nallow_provider='claude'"),
    ] {
        fs::write(&file, other).unwrap();
        finish(&mut f.client(&plan), "claude.toml");
    }

    fs::write(&file, &selected).unwrap();

    for cmd in [
        Claude.submit().replace(" --allow-provider claude", ""),
        Claude
            .submit()
            .replace("--allow-provider claude", "--allow-codex"),
        Claude
            .submit()
            .replace("--allow-provider claude", "--allow-provider codex"),
        Codex
            .submit()
            .replace("--allow-provider codex", "--allow-provider claude"),
    ] {
        finish(&mut f.client(&cmd), "requires");
    }

    assert!(!root.join(".tho").exists() && !f.database().exists());
    assert!(read_log(&f, "workers").is_empty());
    f.calls(&[]);
}
