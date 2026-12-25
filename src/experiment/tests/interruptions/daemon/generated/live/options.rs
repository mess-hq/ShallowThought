//! One requested level from the preview to a replayed publication.

use super::*;

fn text(f: &Fixture, command: &str) -> String {
    let output = f.client(command).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_requested_level_is_shown_before_consent_sent_once_and_kept_as_evidence() {
    for (cli, shown) in [
        (Codex, "model test-model, reasoning effort high, read-only"),
        (
            Claude,
            "model claude-sonnet-4-6, requested effort high, restricted",
        ),
    ] {
        let f = setup(cli, false);
        let file = f.root.path().join(format!("{}.toml", cli.name()));
        let plan = PLAN.replace("codex.toml", &format!("{}.toml", cli.name()));
        let without = text(&f, &plan);
        assert!(!without.contains("effort"), "{without}");
        let selection = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{selection}{}", cli.option("high"))).unwrap();

        // The person reads the level in either form before any grant.
        let with = text(&f, &plan);
        assert!(with.contains(shown), "{with}");
        let key = if cli == Codex { "codex" } else { "provider" };

        let option = if cli == Codex {
            "reasoning_effort"
        } else {
            "effort"
        };

        let data = text(&f, &format!("{plan} --json"));
        let preview: Value = serde_json::from_str(&data[data.find('{').unwrap()..]).unwrap();
        let runtime = &preview["effective"]["assignment"][key];
        assert_eq!(runtime[option], "high");
        assert!(read_log(&f, "workers").is_empty());

        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        let id = receipt["run_id"].as_str().unwrap();
        let view = f.wait_state(id, "paused");
        assert_eq!(view["worker"][key][option], "high", "{view}");
        assert_eq!(view["plan_id"], preview["plan_id"]);
        let status = text(&f, &format!("tho status {id}"));
        assert!(
            status.contains(&shown.replacen("model", "requested", 1)),
            "{status}"
        );

        let pair = match cli {
            Codex => ["-c", "model_reasoning_effort=\"high\""],
            Claude => ["--effort", "high"],
        };

        let args = read_log(&f, "argv");
        let sent = args.windows(2).filter(|next| *next == pair).count();
        assert_eq!(sent, 1, "{args:?}");
        assert_eq!(args.iter().filter(|a| a.contains("effort")).count(), 1);
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
        let checks = usize::from(cli == Claude);
        assert_eq!(read_log(&f, "preflights").len(), checks);
        assert!(
            read_log(&f, "status-argv")
                .iter()
                .all(|a| !a.contains("effort"))
        );

        // Neither the settings nor the CLI are needed from here on.
        fs::remove_file(&file).unwrap();
        fs::remove_file(f.root.path().join("fixture-cli")).unwrap();
        let sha = view["worker"]["candidate_sha256"].as_str().unwrap();
        finish(&mut f.client(&trust(id, sha)), "");
        f.wait_state(id, "finished");
        owner.stop(&f);

        // Codex reports never named the level, and replay compares them.
        let report = f.file("report.txt");
        assert_eq!(
            report.contains("requested model claude-sonnet-4-6, requested effort high\n"),
            cli == Claude
        );
        assert_eq!(report.contains("effort"), cli == Claude, "{report}");
        verify(&f.out, false).unwrap();

        let mut record = f.record();
        assert_eq!(record["version"], if cli == Codex { 4 } else { 5 });
        let saved = "/plan/effective/assignment";
        assert_eq!(record.pointer(saved).unwrap()[key][option], "high");
        record.pointer_mut(saved).unwrap()[key][option] = json!("low");
        f.replace_record(&record);
        refuse_before_execution(&f.out);
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    }
}
