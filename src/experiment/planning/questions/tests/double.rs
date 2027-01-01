//! A scripted Codex executable. Capture stdin before replying, check the
//! entire working directory (including dot files) and count every invocation.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

const OPERATOR: &str = r#"
version = 1
max_elapsed_seconds = 30
[providers.codex]
executable = "offline"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.writer]
provider = "codex"
model = "offline-planner"
[agents.critic]
provider = "codex"
model = "offline-reviewer"
[roles]
planner = "writer"
methodology_reviewer = "critic"
"#;

const PROGRAM: &str = r#"#!/bin/sh
set -eu
test "$HOME" -ef .
n=1
while test -f "$CODEX_HOME/$n.stdin"; do n=$((n+1)); done
/bin/cat > "$CODEX_HOME/$n.stdin"
printf '%s\n' "$@" > "$CODEX_HOME/$n.args"
printf '%s\n' "$PWD" > "$CODEX_HOME/$n.workspace"
for file in * .[!.]* ..?*; do
    if test -e "$file" || test -L "$file"; then
        test "$file" = response.schema.json || exit 31
    fi
done
/bin/cat response.schema.json > "$CODEX_HOME/$n.schema"
/bin/cat "$CODEX_HOME/$n.reply"
"#;

pub(super) fn install(root: &Path, omit: bool) {
    let home = root.join("state");
    fs::create_dir(&home).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(home.join("environment.toml"), OPERATOR).unwrap();
    let login = root.join("login");
    fs::create_dir(&login).unwrap();
    let exe = root.join("offline");
    fs::write(&exe, PROGRAM).unwrap();
    fs::set_permissions(exe, fs::Permissions::from_mode(0o700)).unwrap();
    let mut ids = Vec::new();
    let mut observations = Vec::new();

    if !omit {
        ids.push("s001");
        observations.push(json!({
            "claim":"The method prescribes alternating the order.",
            "source_id":"s001","first":2,"last":2,"quote":"Alternate the order"
        }));
    }

    let decision = "Does a shorter interval warrant confirmation?";
    let plan = json!({"version":1,"answer":{
        "kind":"proposal","decision":decision,"constraints":"Keep totals equal.",
        "user_statements":"No slower scans.","observations":observations,
        "hypotheses":["Less busy polling.","More wakeups."],"unknowns":"CPU cost.",
        "first_test":"Compare two intervals in pairs.","rationale":"Control drift.",
        "comparisons":[{"vary":"Interval","hold_fixed":"Tree","measure":"CPU and time",
            "correctness":"Equal totals","predictions":["Less CPU","More CPU"]}],
        "stop":"Stop on a mismatch.","reuse":"None.","evaluator_work":"Check totals.",
        "resources":"One host.","assumptions":"Stable load.","permissions":"Ask first.",
        "suggested_thresholds":"None."
    }});
    let review = json!({"version":1,"answer":{
        "kind":"assessment","outcome":"supported","decision":decision,
        "conclusion":"A paired comparison can rank intervals.","limits":"One tree.",
        "alternative":"Caching can change timing.","decision_test":"Reject unequal totals.",
        "question":"","findings":[]
    }});
    response(&login, 1, json!({"version":1, "ids":ids}));
    response(&login, 2, plan);
    response(&login, 3, review);
}

fn response(dir: &Path, n: usize, message: Value) {
    let model = if n == 3 {
        "offline-reviewer"
    } else {
        "offline-planner"
    };

    let events = [
        json!({"type":"thread.started","thread_id":"offline","model":model}),
        json!({"type":"turn.started"}),
        json!({"type":"item.completed","item":{"id":"item","type":"agent_message","text":message.to_string()}}),
        json!({"type":"turn.completed","usage":{"input_tokens":23,"output_tokens":11}}),
    ];
    let bytes = events.iter().map(|e| format!("{e}\n")).collect::<String>();
    fs::write(dir.join(format!("{n}.reply")), bytes).unwrap();
}
