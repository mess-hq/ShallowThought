//! Research with the operator's default and no flag, from submission through
//! recovery to a copied bundle.

use super::*;

const RESUME: &str = "tho resume --trust-local";
const GRANT: &str = "--allow-provider codex";

/// Makes the fixture's operator file the default and returns the submission.
fn configured(f: &Fixture) -> (PathBuf, String) {
    let submit = args(f).replace("--environment operator.toml ", "");
    fs::remove_file(f.root.path().join("operator.toml")).unwrap();
    (f.configure(OPERATOR), submit)
}

#[test]
fn foreground_and_detached_runs_need_both_grants_but_no_flag() {
    let mut plans = Vec::new();

    for detach in [false, true] {
        let f = setup("narrow");
        let (_, submit) = configured(&f);
        let mut owner = f.serve("");

        for missing in [
            submit.replace(GRANT, ""),
            submit
                .split(" --approve-plan ")
                .next()
                .map(|command| format!("{command} --out result"))
                .unwrap(),
        ] {
            let output = f.client(&missing).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
        }

        f.calls(&[]);

        if detach {
            let receipt = f.json(&format!("{submit} --detach --json"));
            f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
        } else {
            finish(&mut f.client(&submit), "");
        }

        f.calls(ALL);
        owner.stop(&f);
        let record = f.record();
        assert_eq!(record["verdict"], "rejected");
        assert_eq!(
            record["plan"]["sources"]["environment_sha256"],
            bundle::digest(OPERATOR.as_bytes())
        );
        private(&f, &["record.json", "report.txt"]);
        check_disclosure(&f, &f.json("tho status result --json"));
        plans.push(record["plan"].clone());
    }

    assert_eq!(plans[0], plans[1]);
}

// Neither the evidence nor the worker may learn where the settings live.
fn private(f: &Fixture, files: &[&str]) {
    let root = f.root.path();
    let input = fs::read_to_string(root.join("input")).unwrap();

    for text in files.iter().map(|name| f.file(name)).chain([input]) {
        for path in [root.to_str().unwrap(), "environment.toml"] {
            assert!(!text.contains(path), "{path}");
        }
    }
}

#[test]
fn a_renewed_grant_must_match_the_default_that_was_reviewed() {
    let f = setup("narrow");
    let (file, submit) = configured(&f);
    let mut owner = f.serve("candidate");
    let receipt = f.json(&format!("{submit} --detach --json"));
    let id = receipt["run_id"].as_str().unwrap();
    owner.checkpoint("candidate");
    owner.crash();
    let mut owner = f.serve("");
    let renewed = format!("{RESUME} {GRANT} {id}");

    for (settings, reason) in [
        (OPERATOR.replace("test-model", "other"), "matching"),
        (OPERATOR.replace("research-double", "other"), "matching"),
        (format!("max_elapsed_seconds = 299\n{OPERATOR}"), "matching"),
        ("version = 1".into(), "matching Codex environment"),
        ("not toml".into(), "environment.toml"),
    ] {
        fs::write(&file, settings).unwrap();
        finish(&mut f.client(&renewed), reason);
    }

    fs::remove_file(&file).unwrap();
    finish(&mut f.client(&renewed), "no environment selects");
    f.calls(FIRST);
    // A comment changes nothing that was approved.
    fs::write(&file, format!("# restored\n{OPERATOR}")).unwrap();
    finish(
        &mut f.client(&format!("{RESUME} {id}")),
        "unstarted research",
    );
    finish(&mut f.client(&renewed), "");
    let view = f.wait_state(id, "finished");
    assert_eq!(view["deadline_unix_ms"], receipt["deadline_unix_ms"]);
    assert_eq!(view["result"], "rejected");
    f.calls(ALL);
    owner.stop(&f);
}

#[test]
fn a_committed_choice_outlives_its_default_and_its_worker() {
    for lost in [None, Some("not toml")] {
        let f = setup("narrow");
        let (file, submit) = configured(&f);
        let mut owner = f.serve("research-committed");
        let receipt = f.json(&format!("{submit} --detach --json"));
        let id = receipt["run_id"].as_str().unwrap();
        owner.checkpoint("research-committed");
        let before = f.snapshot();
        owner.crash();
        fs::remove_file(f.root.path().join("research-double")).unwrap();

        match lost {
            Some(settings) => fs::write(&file, settings).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }

        let mut owner = f.serve("");
        finish(&mut f.client(&format!("{RESUME} {id}")), "");
        let after = f.wait_state(id, "finished");

        for key in ["plan_id", "deadline_unix_ms", "research"] {
            assert_eq!(after[key], before[key]);
        }

        assert_eq!(
            after["finding"]["selection"],
            before["finding"]["selection"]
        );
        assert_eq!(after["result"], "rejected");
        f.calls(ALL);
        owner.stop(&f);
        copied(&f);
    }
}

/// The copy needs neither the private home nor the worker.
fn copied(f: &Fixture) {
    let away = tempdir().unwrap();
    let root = away.path();
    copy_files(&f.out, &root.join("saved"));

    for tool in ["go", "mv"] {
        fs::copy(f.root.path().join(tool), root.join(tool)).unwrap();
    }

    let run = |args: &str| {
        finish(
            f.client(args)
                .current_dir(root)
                .env("HOME", root)
                .env("PATH", root),
            "",
        )
    };

    run("tho verify saved");
    assert!(!root.join("calls").exists());
    run("tho replay --trust-local saved");
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    let local: Vec<_> = ALL.iter().copied().filter(|c| *c != "research").collect();
    assert_eq!(calls.lines().collect::<Vec<_>>(), local);
    assert!(!root.join(".tho").exists());
}
