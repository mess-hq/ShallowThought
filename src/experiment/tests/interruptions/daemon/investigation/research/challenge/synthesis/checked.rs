//! The same scientific replies as the direct fixture. The shell double
//! records actual process starts and stdin separately from owner evidence.

mod authority;
mod failures;
mod integrity;
mod lifecycle;
mod publication;

use super::*;

const CLAUDE: &str = r#"
version = 1
worker = "reader"
[providers.claude]
executable = "research-double"
cli_version = "2.1.353"
[agents.reader]
provider = "claude"
model = "claude-sonnet-4-6"
"#;

const START: &str = r#"#!/bin/sh
set -eu
[ "$TMPDIR" -ef . ] && [ "$HOME" -ef "$PATH" ] || exit 90
[ -z "${THO_TEST_WORKER_DIR:-}" ] || exit 91
for file in * .[!.]* ..?*; do
    [ ! -e "$file" ] || exit 92
done
previous=
for argument in "$@"; do
    [ "$previous" != --effort ] || echo "$argument" >> "$PATH/efforts"
    previous=$argument
done
case "$*" in
    *"auth status --json")
        echo login >> "$PATH/calls"
        line=
        if IFS= read -r line || [ -n "$line" ]; then
            echo leaked >> "$PATH/calls"
            exit 93
        fi
        phase=research
        if [ -f "$PATH/reopen.stdin" ]; then phase=synthesis; fi
        if [ -f "$PATH/hold-$phase" ]; then
            echo ready > "$PATH/waiting"
            while [ -f "$PATH/hold-$phase" ]; do :; done
        fi
        if [ -f "$PATH/reject-$phase" ]; then
            echo '{"loggedIn":false,"email":"private login marker"}'
        else
            echo '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro","email":"private login marker"}'
        fi
        exit ;;
    "-p "*)
        echo model >> "$PATH/calls"
        input=
        IFS= read -r input || :
        [ -n "$input" ] || exit 94
        echo prompt >> "$PATH/calls"
        echo 'private diagnostic marker' >&2 ;;
    *) exit 95 ;;
esac
"#;

const FULL: &[&str] = &[
    "version",
    "original start",
    "narrow start",
    "login",
    "model",
    "prompt",
    "original left",
    "narrow left",
    "login",
    "model",
    "prompt",
    "original right",
    "narrow right",
    "login",
    "model",
    "prompt",
    "original tail",
    "narrow tail",
    "login",
    "model",
    "prompt",
];

fn native(reply: Value) -> Value {
    json!({
        "type":"result", "subtype":"success", "is_error":false,
        "model":"claude-sonnet-4-6", "structured_output":reply,
        "usage":{"input_tokens":7,"cache_read_input_tokens":4,
                 "cache_creation_input_tokens":2,"output_tokens":8},
        "total_cost_usd":0.03125
    })
}

fn write(f: &Fixture, file: &str, envelope: Value) {
    fs::write(f.root.path().join(file), format!("{envelope}\n")).unwrap();
}

fn fixture_for(mode: &str) -> Fixture {
    let f = match mode {
        "single" => setup("narrow"),
        "chain" => lab(),
        "brief" => enabled(),
        _ => unreachable!(),
    };

    let body = if mode == "single" {
        write(&f, "reply", native(response()));
        SINGLE_REPLY
    } else {
        for (stage, reply) in ["propose", "challenge", "reopen"]
            .into_iter()
            .zip(answers())
        {
            write(&f, stage, native(reply));
        }

        write(&f, "synthesis", native(answer()));
        CHALLENGE
    };

    let root = f.root.path();
    fs::write(root.join("operator.toml"), CLAUDE).unwrap();
    fs::write(root.join("research-double"), format!("{START}{body}")).unwrap();
    f
}

/// The same profile under the same name, with one option added.
fn requesting(level: &str) -> String {
    format!("{CLAUDE}options = {{ effort = \"{level}\" }}\n")
}

fn fixture_requesting(mode: &str, level: &str) -> Fixture {
    let f = fixture_for(mode);
    fs::write(f.root.path().join("operator.toml"), requesting(level)).unwrap();
    f
}

/// The value of every `--effort` that any process received, login checks
/// included.
fn efforts(f: &Fixture) -> Vec<String> {
    let text = fs::read_to_string(f.root.path().join("efforts")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

fn submit(f: &Fixture) -> String {
    args(f).replace("--allow-provider codex", "--allow-provider claude")
}

fn begin(f: &Fixture) -> String {
    let receipt = f.json(&format!("{} --detach --json", submit(f)));
    receipt["run_id"].as_str().unwrap().to_owned()
}

fn done(f: &Fixture) -> Value {
    let mut owner = f.serve("");
    let id = begin(f);
    let view = f.wait_state(&id, "finished");
    owner.stop(f);
    verify(&f.out, false).unwrap();
    view
}

#[test]
fn the_widest_brief_still_fits_with_its_worker_and_partial_usage() {
    for (f, worker) in [
        (
            fixture_for("brief"),
            "Worker      Claude Code · claude-sonnet-4-6 · CLI 2.1.353 declared\n",
        ),
        (
            fixture_requesting("brief", "medium"),
            "Worker      claude-sonnet-4-6, requested effort medium · CLI 2.1.353 declared\n",
        ),
    ] {
        widest(&f, worker);
    }
}

fn widest(f: &Fixture, worker: &str) {
    let id = "r".repeat(64);
    let (challenger, brief) = super::bounds::wide_replies(&id);
    let [first, _, last] = answers();

    for (stage, reply) in [
        ("propose", first),
        ("challenge", challenger),
        ("reopen", last),
        ("synthesis", brief),
    ] {
        let mut data = native(reply);
        data["usage"] = if stage == "reopen" {
            json!({"output_tokens":1})
        } else {
            json!({"input_tokens":u64::MAX, "cache_read_input_tokens":0,
                   "cache_creation_input_tokens":0, "output_tokens":u64::MAX})
        };
        write(f, stage, data);
    }

    done(f);
    let text = summary(f);
    assert!(text.contains(worker), "{text}");
    assert!(text.contains(&format!("Still fits  {id}")));
    assert!(text.contains("55340232221128654845 input, 55340232221128654845 output"));
    assert!(text.contains("3 of 4 attempts"));
    assert_eq!(text.lines().filter(|l| l.starts_with("  > ")).count(), 7);
    verification::check_views(&f.out);
    f.calls(FULL);
}

#[test]
fn all_modes_use_one_approved_runtime_with_a_private_check_per_call() {
    for (mode, count) in [("single", 8), ("chain", 18), ("brief", 21)] {
        let f = fixture_for(mode);
        let view = done(&f);
        f.calls(&FULL[..count]);
        let record = f.record();
        let policy = &record["plan"]["effective"]["investigation"]["research"];
        assert_eq!(record["version"], 10);
        assert_eq!(view["research_runtime"], policy["runtime"]);
        assert_eq!(
            policy["runtime"]["provider"]["policy"],
            "restricted-print-v2"
        );
        assert_eq!(view["result"], "rejected");
        assert_eq!(record["investigation"]["finding"], view["finding"]);
        assert_eq!(mode == "single", view.get("research").is_some());
        assert_eq!(mode != "single", view.get("turns").is_some());
        assert_eq!(mode == "brief", view.get("synthesis").is_some());
        assert!(f.file("report.txt").contains("Claude Code CLI 2.1.353"));
        assert!(details(&f).contains("0.03125 USD"));

        for turn in view
            .get("research")
            .into_iter()
            .chain(view["turns"].as_array().into_iter().flatten())
            .chain(view.get("synthesis").map(|_| attempt(&view)))
        {
            assert_eq!(turn["billed_cost"], "unknown");
            let done = &turn["completion"];
            assert_eq!(done["delivery"], "model_started");
            assert!(done["disposition"]["accepted"].is_object());
            let obs = &done["observation"];
            assert_eq!(obs["observed_model"], "claude-sonnet-4-6");
            assert_eq!(obs["usage"]["input_tokens"], 13);
            assert_eq!(obs["usage"]["uncached_input_tokens"], 7);
            assert_eq!(obs["estimated_cost_usd"], 0.03125);
        }

        for marker in [
            "private login marker",
            "private diagnostic marker",
            f.root.path().to_str().unwrap(),
        ] {
            for name in ["record.json", "report.txt"] {
                assert!(!f.file(name).contains(marker));
            }
        }

        assert_eq!(
            replay_steps(&f.out).len(),
            if mode == "single" { 5 } else { 9 }
        );
        verification::check_views(&f.out);
    }
}

/// One explicit value reaches each model call once, whatever its role. The
/// login check runs first with its own fixed arguments.
#[test]
fn a_requested_effort_belongs_to_the_model_calls_alone() {
    for (mode, calls, count) in [("single", 1, 8), ("chain", 3, 18), ("brief", 4, 21)] {
        let plain = fixture_for(mode);
        let f = fixture_requesting(mode, "high");
        assert_ne!(submit(&f), submit(&plain), "the plan has to change");
        let command = "tho plan choose --project source/tho.toml --environment operator.toml";
        let preview = String::from_utf8(f.client(command).output().unwrap().stdout).unwrap();
        assert!(
            preview.contains("Claude Code · claude-sonnet-4-6 · requested effort high, CLI"),
            "{preview}"
        );

        let view = done(&f);
        assert_eq!(efforts(&f), vec!["high"; calls]);
        f.calls(&FULL[..count]);

        let record = f.record();
        let policy = &record["plan"]["effective"]["investigation"]["research"];
        assert_eq!(record["version"], 10);
        assert_eq!(policy["runtime"]["provider"]["effort"], "high");
        assert_eq!(view["research_runtime"], policy["runtime"]);
        assert!(f.file("report.txt").contains(
            "Claude Code CLI 2.1.353 (declared), model claude-sonnet-4-6 requested, requested effort high, restricted"
        ));
        verification::check_views(&f.out);

        // Nothing but the choice itself differs from an option-free run.
        done(&plain);
        assert!(efforts(&plain).is_empty());
        let mut other = plain.record();
        let runtime = "/plan/effective/investigation/research/runtime/provider";
        let provider = other.pointer_mut(runtime).unwrap().as_object_mut().unwrap();
        assert!(!provider.contains_key("effort"));
        provider.insert("effort".into(), json!("high"));
        assert_eq!(
            other["plan"]["effective"], record["plan"]["effective"],
            "{mode}"
        );
    }
}

/// The provider, profile and grant all stay the same. Only the level that
/// the person saw has changed since the preview.
#[test]
fn an_effort_edit_retires_a_research_plan_that_was_not_submitted() {
    let f = fixture_requesting("brief", "low");
    let seen = submit(&f);
    fs::write(f.root.path().join("operator.toml"), requesting("high")).unwrap();
    let mut owner = f.serve("");

    for flag in ["--foreground", "--detach"] {
        let output = f.client(&format!("{seen} {flag}")).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(!f.database().exists());
        f.calls(&[]);
    }

    owner.stop(&f);
    done(&f);
    assert_eq!(efforts(&f), ["high"; 4]);
}

#[test]
fn switching_requires_the_new_plan_and_grant_including_foreground() {
    let f = enabled();
    let old = args(&f);
    let root = f.root.path();
    fs::write(root.join("operator.toml"), CLAUDE).unwrap();
    let new = submit(&f);
    assert_ne!(old.replace("provider codex", "provider claude"), new);
    let checked = fixture_for("brief");
    assert_eq!(new, submit(&checked));
    let mut owner = checked.serve("");

    for flag in ["--foreground", "--detach"] {
        for bad in [
            old.clone(),
            old.replace("provider codex", "provider claude"),
            new.replace("--allow-provider claude", ""),
            new.replace("--allow-provider claude", "--allow-codex"),
            new.replace("provider claude", "provider codex"),
        ] {
            let output = checked.client(&format!("{bad} {flag}")).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{output:?}");
            assert!(!checked.database().exists());
            checked.calls(&[]);
        }
    }

    finish(&mut checked.client(&format!("{new} --foreground")), "");
    owner.stop(&checked);
    checked.calls(FULL);
    assert_eq!(checked.record()["version"], 10);
}

// Exercise the second existing runtime and its structured output with
// disposable shell events only. No synthesis grant applies to this policy.
#[test]
fn adaptive_directions_have_separate_checked_deliveries_and_complete_usage() {
    use super::super::adaptive;

    let f = adaptive::adaptive();
    let root = f.root.path();
    let path = root.join("research-double");
    let program = fs::read_to_string(&path).unwrap();
    fs::write(path, program.replacen(DOUBLE_SETUP, START, 1)).unwrap();
    fs::write(root.join("operator.toml"), requesting("medium")).unwrap();

    for (stage, mut answer) in adaptive::responses() {
        if stage == "direct" || stage == "next" {
            answer["reason"] = json!("x".repeat(256));
        }

        if stage == "rival" {
            answer["explanations"][0]["id"] = json!("r".repeat(64));
        }

        let mut envelope = native(answer);
        envelope["usage"] = json!({"input_tokens":u64::MAX, "cache_read_input_tokens":0,
            "cache_creation_input_tokens":0, "output_tokens":u64::MAX});
        write(&f, stage, envelope);
    }

    let view = done(&f);
    assert_eq!(f.record()["version"], 11);
    assert_eq!(view["finding"]["survivors"], json!(["first"]));
    assert_eq!(efforts(&f), ["medium"; 4]);

    for turn in view["turns"].as_array().unwrap() {
        assert_eq!(turn["completion"]["delivery"], "model_started");
        assert_eq!(turn["billed_cost"], "unknown");
    }

    let text = summary(&f);
    assert!(text.contains("73786976294838206460 in, 73786976294838206460 out"));
    assert!(text.contains("Billed cost unknown"));
    assert!(details(&f).contains("requested effort medium"));
    verification::check_views(&f.out);
    f.calls(&[
        "version",
        "original start",
        "narrow start",
        "login",
        "model",
        "prompt",
        "original left",
        "narrow left",
        "login",
        "model",
        "prompt",
        "original right",
        "narrow right",
        "login",
        "model",
        "prompt",
        "login",
        "model",
        "prompt",
        "original tail",
        "narrow tail",
    ]);
}
