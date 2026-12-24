//! Keep attempt provenance and any known usage even when no answer survives.

use super::*;

#[test]
fn a_known_launch_failure_settles_once_without_an_alternate_executable() {
    let f = enabled();
    let mut owner = f.serve("research-committed-3");
    let receipt = start(&f);
    owner.checkpoint("research-committed-3");
    fs::remove_file(f.root.path().join("research-double")).unwrap();
    owner.release();
    let view = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    owner.stop(&f);
    let done = &attempt(&view)["completion"];
    assert_eq!(done["disposition"]["failed"], "launch");
    assert!(done["observation"]["observed_model"].is_null());
    assert_eq!(view["result"], "rejected");
    assert!(summary(&f).contains("worker could not start"));
    assert!(summary(&f).contains("1 synthesis attempt"));
    assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
    f.calls(CALLS);
}

#[test]
fn provider_errors_preserve_the_assessment_and_known_usage() {
    for (kind, observed) in [
        ("model", Some("other-model")),
        ("quota", None),
        ("process", Some("test-model")),
        ("protocol", None),
    ] {
        let f = enabled();
        let path = f.root.path().join("synthesis");

        match kind {
            "model" => {
                let events = fs::read_to_string(&path).unwrap();
                fs::write(path, events.replace("test-model", "other-model")).unwrap();
            }
            "quota" => fs::write(
                path,
                r#"{"type":"error","message":"quota exhausted"}"#.to_owned() + "\n",
            )
            .unwrap(),
            "process" => {
                File::create(path.with_extension("fail")).unwrap();
            }
            _ => fs::write(path, "private invalid stream\n").unwrap(),
        }

        let view = completed(&f);
        let attempt = attempt(&view);
        let done = &attempt["completion"];
        assert_eq!(done["disposition"]["failed"], kind, "{done}");
        assert_eq!(attempt["requested_model"], "test-model");
        assert_eq!(view["result"], "rejected");
        let text = summary(&f);
        assert!(text.contains("Worker claim") && !text.contains("Worker interpretation"));
        assert!(!f.file("record.json").contains("private invalid stream"));

        if let Some(observed) = observed {
            assert_eq!(done["observation"]["observed_model"], observed);
            assert!(text.contains("84 input, 304 output"));
        } else {
            assert!(text.contains("63 input, 228 output"));
            assert!(text.contains("usage reported for 3 of 4 attempts"));
        }

        assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
        all_calls(&f);
    }
}

#[test]
fn invalid_messages_are_accounted_for_without_quoting_rejected_prose() {
    let original = answer().to_string();

    for (problem, text) in [
        ("malformed", original.replacen('{', r#"{"version":1,"#, 1)),
        (
            "malformed",
            original.replacen('{', r#"{"winner":"first","#, 1),
        ),
        ("oversized", "x".repeat(4097)),
        ("parent", original.replace("PARENT", &"a".repeat(64))),
        (
            "text",
            original.replace("The change", r"An unsafe \u001b change"),
        ),
        ("text", original.replace("The change", &"界".repeat(81))),
    ] {
        let f = enabled();
        fs::write(f.root.path().join("synthesis"), events(&text)).unwrap();
        let view = completed(&f);
        let done = &attempt(&view)["completion"];
        let rejected = &done["disposition"]["invalid"];
        assert_eq!(rejected["problem"], problem, "{done}");
        assert!(rejected["sha256"].as_str().is_some_and(|id| id.len() == 64));
        let text = summary(&f);
        assert!(text.contains("Candidate   REJECTED") && text.contains("Worker claim"));
        assert!(text.contains("84 input, 304 output"));
        assert!(!f.file("record.json").contains("Trace the input"));
        assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
        all_calls(&f);
    }
}

/// A registered structured reply still needs explicit research eligibility.
#[test]
fn a_new_registration_does_not_opt_in_to_research_or_synthesis() {
    let settings = r#"
version = 1
worker = "echo"
[providers.echo]
executable = "fixture-echo"
cli_version = "1.0.0"
[agents.echo]
provider = "echo"
model = "fixture"
"#;
    refuses(&setup("narrow"), "echo", settings);
    refuses(&lab(), "echo", settings);
    refuses(&enabled(), "echo", settings);
}

fn refuses(f: &Fixture, name: &str, settings: &str) {
    let root = f.root.path();
    let submit = args(f);
    let file = root.join("operator.toml");
    fs::write(&file, settings).unwrap();
    // Any launch at all would reach this copy and be logged.
    let double = root.join(format!("fixture-{name}"));
    fs::copy(root.join("research-double"), double).unwrap();

    let preview = definition::preview(
        Some(root.join("source/tho.toml")),
        &Selected::Explicit(file),
        "choose",
        true,
    );
    let error = preview.unwrap_err().to_string();
    let reason = "research requires an eligible Codex or Claude Code environment";
    assert!(error.contains(reason), "{error}");
    let mut owner = f.serve("");

    for (grant, reason) in [
        ("codex", "requires a matching Codex environment"),
        (name, reason),
    ] {
        let submit = submit.replace("provider codex", &format!("provider {grant}"));
        finish(&mut f.client(&submit), reason);
    }

    owner.stop(f);
    f.calls(&[]);
    assert!(!f.out.exists());
}
