//! A real child and the production Codex adapter, with isolated native
//! events and a separate log at the process boundary. No external tools.

mod challenge;
mod environment;
mod integrity;
mod lifecycle;
mod replies;

use super::*;

const RESEARCH: &str = r#"
version = 1
claim = "private claim marker"
candidate = "impl"
evaluator = "check"

[investigation]
question = "Which related input separates the explanations?"
rule = "minimax-v1"
first = "start"

[investigation.research]
requirements = "Return ten times the input byte."
framing = "One unsigned byte."
"#;

const OPERATOR: &str = r#"
version = 1
worker = "codex"
[providers.codex]
executable = "research-double"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.codex]
provider = "codex"
model = "test-model"
"#;

const DOUBLE_SETUP: &str = r#"#!/bin/sh
set -eu
printf 'research\n' >> "$PATH/calls"
printf '%s\n' "$@" > "$PATH/argv"
[ "$HOME" -ef . ] && [ "$TMPDIR" -ef . ] || exit 89
[ -z "${THO_TEST_WORKER_DIR:-}" ] || exit 90
for file in * .[!.]* ..?*; do
    if [ -e "$file" ]; then printf '%s\n' "$file" >> "$PATH/files"; fi
done
while IFS= read -r line; do printf '%s\n' "$line"; done < response.schema.json > "$PATH/schema"
input=
IFS= read -r input || :
printf '%s' "$input" > "$PATH/input"
printf 'private diagnostic marker\n' >&2
if [ -f "$PATH/block" ]; then
    while [ -f "$PATH/block" ]; do :; done
fi
"#;

const SINGLE_REPLY: &str = r#"while IFS= read -r line; do printf '%s\n' "$line"; done < "$PATH/reply"
if [ -f "$PATH/fail" ]; then exit 7; fi
"#;

const FIRST: &[&str] = &["version", "original start", "narrow start"];
const RESEARCHED: &[&str] = &["version", "original start", "narrow start", "research"];
const ALL: &[&str] = &[
    "version",
    "original start",
    "narrow start",
    "research",
    "original left",
    "narrow left",
];

fn response() -> Value {
    json!({
        "abstention":"",
        "explanations":[
            {"id":"local", "explanation":"Only the first input changes.", "parent":"start",
             "first_difference":0, "predictions":[
                {"probe":"left","output":[20]}, {"probe":"right","output":[30]}]},
            {"id":"extended", "explanation":"The next input changes too.", "parent":"start",
             "first_difference":0, "predictions":[
                {"probe":"left","output":[21]}, {"probe":"right","output":[30]}]}
        ]
    })
}

fn events(message: &str) -> String {
    [
        json!({"type":"thread.started","thread_id":"private session marker"}),
        json!({"type":"turn.started","model":"test-model"}),
        json!({"type":"item.completed","item":{"type":"reasoning","id":"r","text":"private reasoning marker"}}),
        json!({"type":"item.completed","item":{"type":"agent_message","id":"a","phase":"final_answer","text":message}}),
        json!({"type":"turn.completed","usage":{"input_tokens":21,"cached_input_tokens":4,"output_tokens":76}}),
    ].iter().map(|e| format!("{e}\n")).collect()
}

fn setup(candidate: &str) -> Fixture {
    let f = project(candidate, RESEARCH);
    let root = f.root.path();
    fs::write(root.join("operator.toml"), OPERATOR).unwrap();
    double(
        &root.join("research-double"),
        format!("{DOUBLE_SETUP}{SINGLE_REPLY}"),
    );
    fs::write(root.join("reply"), events(&response().to_string())).unwrap();
    f
}

fn args(f: &Fixture) -> String {
    let root = f.root.path();
    let preview = definition::preview(
        Some(root.join("source/tho.toml")),
        &Selected::Explicit(root.join("operator.toml")),
        "choose",
        true,
    )
    .unwrap();
    let plan: Value = serde_json::from_str(&preview).unwrap();
    let approved = plan["plan_id"].as_str().unwrap();
    format!(
        "tho run choose --project source/tho.toml --environment operator.toml --allow-provider codex --approve-plan {approved} --out result"
    )
}

fn start(f: &Fixture) -> Value {
    f.json(&format!("{} --detach --json", args(f)))
}

fn complete(f: &Fixture) -> Value {
    let mut owner = f.serve("");
    let receipt = start(f);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "finished");
    owner.stop(f);
    let record = f.record();
    assert_eq!(record["version"], 7);
    assert_eq!(record["verdict"], view["result"]);
    assert_eq!(record["investigation"]["research"], view["research"]);
    assert_eq!(record["investigation"]["finding"], view["finding"]);
    assert_eq!(
        record,
        serde_json::from_str::<Value>(&verify(&f.out, true).unwrap()).unwrap()
    );
    view
}

#[test]
fn worker_sees_only_public_inputs_after_the_first_observation() {
    let f = setup("narrow");
    let view = complete(&f);
    f.calls(ALL);
    check_disclosure(&f, &view);
    assert!(summary(&f).contains("Only \"local\" still fits (1 prediction tested)."));
    assert!(summary(&f).contains("21 input, 76 output"));
    assert!(details(&f).contains("extended  ruled out by left (1 prediction tested)"));
    let turn = &view["research"];
    let completion = &turn["completion"];
    assert_eq!(completion["observation"]["observed_model"], "test-model");
    assert_eq!(completion["observation"]["usage"]["input_tokens"], 21);
    assert_eq!(completion["observation"]["usage"]["output_tokens"], 76);
    let finding = &view["finding"];
    assert_eq!(
        finding["selection"]["response_id"],
        completion["response_id"]
    );
    assert_eq!(
        finding["selection"]["parent_observation_sha256"],
        turn["parent_observation_sha256"]
    );
    assert_eq!(finding["proposal"], response());
    assert_eq!(finding["survivors"], json!(["local"]));
    assert_eq!(finding["contradicted_by"], json!({"extended":"left"}));
    assert_eq!(finding["unchecked"], json!(["right"]));
    assert_eq!(view["result"], "rejected");
    assert_eq!(f.file("candidate"), "narrow");
    let report = f.file("report.txt");
    assert!(report.contains("Worker claim") && report.contains("Ruled out    extended by left"));

    for private in [
        "private session marker",
        "private diagnostic marker",
        "private reasoning marker",
    ] {
        for text in [report.clone(), f.file("record.json"), view.to_string()] {
            assert!(!text.contains(private));
        }

        assert!(
            !fs::read(f.database())
                .unwrap()
                .windows(private.len())
                .any(|w| w == private.as_bytes())
        );
    }
}

/// Published reports never named this option, and replay compares them byte
/// for byte. The record, the status and the command carry it instead.
#[test]
fn a_codex_effort_is_saved_and_sent_but_not_added_to_the_report() {
    let f = setup("narrow");
    let option = "options = { reasoning_effort = \"high\" }\n";
    fs::write(
        f.root.path().join("operator.toml"),
        format!("{OPERATOR}{option}"),
    )
    .unwrap();
    let view = complete(&f);
    f.calls(ALL);
    let argv = fs::read_to_string(f.root.path().join("argv")).unwrap();
    assert_eq!(argv.matches("model_reasoning_effort=\"high\"").count(), 1);
    let runtime = &f.record()["plan"]["effective"]["investigation"]["research"]["runtime"];
    assert_eq!(runtime["codex"]["reasoning_effort"], "high");
    assert_eq!(&view["research_runtime"], runtime);
    assert!(!f.file("report.txt").contains("effort"));
}

fn check_disclosure(f: &Fixture, view: &Value) {
    let root = f.root.path();
    let read = |name| fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(read("files"), "response.schema.json\n");
    let schema: Value = serde_json::from_str(&read("schema")).unwrap();
    assert_eq!(schema["required"], json!(["abstention", "explanations"]));
    let args = read("argv");

    for expected in [
        "--ephemeral",
        "read-only",
        "--ignore-user-config",
        "--no-subagents",
        "shell_tool",
        "test-model",
        "--json",
        "response.schema.json",
    ] {
        assert!(args.lines().any(|arg| arg == expected));
    }

    let sent: Value = serde_json::from_str(&read("input")).unwrap();
    let turn = &view["research"];
    assert_eq!(sent, turn["request"]);
    assert_eq!(
        sent["first"],
        json!({"probe":"start","input":[1],"expected":[10],"actual":[11],"after":[1]})
    );
    assert_eq!(
        sent["unused"],
        json!([{"probe":"right","input":[3]},{"probe":"left","input":[2]}])
    );
    assert_eq!(
        sent["remaining_ms"],
        view["deadline_unix_ms"].as_u64().unwrap() - turn["started_unix_ms"].as_u64().unwrap()
    );
    assert_eq!(sent["remaining_probes"], 1);
    assert_eq!(sent["requirements"], "Return ten times the input byte.");
    assert_eq!(sent["framing"], "One unsigned byte.");

    for marker in [
        "narrow",
        "private claim marker",
        "test-model",
        "source/tho.toml",
        "trusted evaluator",
        "extended",
        "[20]",
        "[30]",
        "original",
        "assignment_id",
        view["plan_id"].as_str().unwrap(),
        view["run_id"].as_str().unwrap(),
        turn["id"].as_str().unwrap(),
        turn["request_id"].as_str().unwrap(),
    ] {
        assert!(!read("input").contains(marker), "{marker}");
    }
}

#[test]
fn reasoned_abstention_keeps_the_first_rejection_replayable() {
    let f = setup("narrow");
    let answer = json!({"abstention":"No supported distinction.","explanations":[]});
    fs::write(f.root.path().join("reply"), events(&answer.to_string())).unwrap();
    let view = complete(&f);
    f.calls(RESEARCHED);
    assert_eq!(view["result"], "rejected");
    assert_eq!(view["finding"]["stop_reason"], "abstained");
    assert_eq!(view["finding"]["proposal"], answer);
    assert!(view["finding"]["selection"].is_null());
    assert!(f.file("report.txt").contains("No supported distinction."));
    assert!(summary(&f).contains("Research    ABSTAINED"));
    assert!(summary(&f).contains("No predictions were tested."));
    assert!(details(&f).contains("Worker abstention \"No supported distinction.\""));
    let mut steps = vec![];
    let replay = replay_with(&f.out, |_, step| {
        steps.push(step);
        success(&f.file(&format!("{}.stdout", step.name())))
    })
    .unwrap();
    assert_eq!(steps, Step::INVESTIGATION[..3]);
    assert!(replay.contains("REPLAY AGREES") && replay.contains("abstained"));
    f.calls(RESEARCHED);
}
