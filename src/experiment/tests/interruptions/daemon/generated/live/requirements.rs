use super::*;

const TASK: &str = include_str!("../../../../../../../examples/ferret/propose.toml");
const BASELINE: &str = include_str!("../../../../../../../examples/ferret/baseline.go");
const PROMPT: &str = include_str!("../../../../../../../examples/ferret/public/prompt.txt");
const ARGV: &str = include_str!("../../../../../../../examples/ferret/public/argv.txt");
const SCHEMA: &str =
    include_str!("../../../../../../../examples/ferret/public/response.schema.json");

fn preview(f: &Fixture, cli: Cli) -> Value {
    let plan = PLAN.replace("codex.toml", &format!("{}.toml", cli.name()));
    let output = f.client(&format!("{plan} --json")).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(&text[text.find('{').unwrap()..]).unwrap()
}

#[test]
fn public_requirements_are_bound_to_the_plan_and_private_stdin() {
    for cli in PROVIDERS {
        let f = setup(cli, false);
        let root = f.root.path();
        let campaign = root.join("draft/propose.toml");
        // Keep the hermetic Git and assessor doubles. Only their blob and
        // registered evaluator name differ from the legacy fixture.
        let git = root.join("git");
        let script = fs::read_to_string(&git).unwrap();
        let revision = "4d055c2dce0e5926d98e617f0cc862e2345e1fda";
        let blob = format!("printf '%s' '{}'", BASELINE.replace('\'', "'\\''"));
        fs::write(
            git,
            script
                .replace(PIN, revision)
                .replace("printf 'original'", &blob),
        )
        .unwrap();
        let project = root.join("draft/tho.toml");
        let registration = fs::read_to_string(&project).unwrap();
        fs::write(project, registration.replace("dedup", "strings")).unwrap();
        fs::rename(
            root.join("draft/dedup.toml"),
            root.join("draft/strings.toml"),
        )
        .unwrap();
        fs::write(&campaign, TASK).unwrap();
        let plan = preview(&f, cli);
        let task = &plan["effective"]["assignment"];
        assert!(
            task["requirements"]
                .as_str()
                .unwrap()
                .contains("func writeString")
        );
        assert_eq!(
            plan["input_sha256"]["baseline"],
            bundle::digest(BASELINE.as_bytes())
        );
        assert_eq!(plan["candidate"], "pending");
        assert!(!plan.to_string().contains("dedup"));
        fs::write(&campaign, TASK.replace("every byte", "each byte")).unwrap();
        assert_ne!(preview(&f, cli)["plan_id"], plan["plan_id"]);
        fs::write(&campaign, TASK).unwrap();

        cli.respond(&f, BASELINE, false);
        let mut owner = f.serve("");
        let receipt = f.json(&cli.submit());
        assert_eq!(receipt["plan_id"], plan["plan_id"]);
        let id = receipt["run_id"].as_str().unwrap();
        f.wait_state(id, "paused");
        assert_eq!(fs::read(root.join("prompt")).unwrap(), PROMPT.as_bytes());
        assert_eq!(read_log(&f, "schema"), [SCHEMA]);

        if matches!(cli, Codex) {
            // The frozen list is for the trial's model and includes the
            // setting its launcher adds after the verb. The rest is ours.
            let adapter = ARGV
                .replacen("-c\nmodel_reasoning_effort=\"medium\"\n", "", 1)
                .replacen("gpt-6.2-sol", cli.model(), 1);
            assert_ne!(adapter, ARGV);
            assert_eq!(fs::read_to_string(root.join("argv")).unwrap(), adapter);
        }

        assert!(!PROMPT.contains("dedup"));
        f.calls(&[]);
        fs::remove_file(campaign).unwrap();
        finish(
            &mut f.client(&trust(id, &bundle::digest(BASELINE.as_bytes()))),
            "",
        );
        let end = f.wait_state(id, "finished");
        assert_eq!(end["result"], "passed");
        owner.stop(&f);
        let mut record = f.record();
        assert_eq!(&record["plan"]["effective"]["assignment"], task);
        assert!(f.file("report.txt").contains("func writeString"));
        record["plan"]["effective"]["assignment"]["requirements"] = json!("different");
        f.replace_record(&record);
        assert!(refuse_before_execution(&f.out).contains("frozen plan"));
        assert_eq!(read_log(&f, "workers"), [cli.verb()]);
    }
}

#[test]
fn explicit_requirements_must_be_bounded_and_reviewable() {
    let f = setup(Codex, false);
    let file = f.root.path().join("draft/propose.toml");
    let original = fs::read_to_string(&file).unwrap();
    let old = preview(&f, Codex);
    assert!(old["effective"]["assignment"].get("requirements").is_none());

    for text in ["", "   ", "hidden\\u202E", &"λ".repeat(2049)] {
        fs::write(&file, format!("{original}requirements = \"{text}\"")).unwrap();
        finish(&mut f.client(PLAN), "requirements");
    }

    fs::write(
        &file,
        format!("{original}requirements = '{}'", "λ".repeat(2048)),
    )
    .unwrap();
    let bounded = preview(&f, Codex);
    assert_ne!(old["plan_id"], bounded["plan_id"]);
    assert!(read_log(&f, "workers").is_empty());
}
