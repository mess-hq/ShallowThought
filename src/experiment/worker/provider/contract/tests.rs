//! Every registered CLI against one contract. The doubles are absolute
//! paths in a temporary directory, so no installed CLI can be found.

mod double;
mod managed;
mod options;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clap::ValueEnum;
use serde_json::{Value, json};

use super::*;
use crate::experiment::{
    investigation::research::FailureKind,
    worker::{
        ReadOnlyReply, ReadOnlyWorkspace,
        provider::{Installation, Launch, Options, Profile, Provider},
    },
};
use double::Double;

const SCHEMA: &str = r#"{"type":"object"}"#;
const TASKS: [Task<'static>; 2] = [Task::Candidate, Task::Reply(SCHEMA)];

/// What a new built-in has to supply before this suite compiles.
struct Fixture {
    program: &'static str,
    version: &'static str,
    /// A version that this CLI's own rules refuse.
    stale: &'static str,
    model: &'static str,
    checked: bool,
    /// The variables that follow the directory of each phase.
    workspace: &'static [&'static str],
    /// The variables that select the approved account in every phase.
    account: &'static [(&'static str, &'static str)],
    /// Native output around one JSON answer.
    native: fn(&Value) -> String,
}

fn fixture(provider: Provider) -> Fixture {
    match provider {
        Provider::Codex => Fixture {
            program: "/offline/codex",
            version: "0.179.0",
            stale: "0.179",
            model: "test-model",
            checked: false,
            workspace: &["HOME", "TMPDIR"],
            account: &[("CODEX_HOME", "/offline/login")],
            native: |answer| {
                [
                    json!({"type":"thread.started","thread_id":"offline"}),
                    json!({"type":"turn.started"}),
                    json!({"type":"item.completed","item":{
                        "id":"one","type":"agent_message","text":answer.to_string()}}),
                    json!({"type":"turn.completed","usage":{"input_tokens":11,"output_tokens":7}}),
                ]
                .map(|event| format!("{event}\n"))
                .concat()
            },
        },
        Provider::Claude => Fixture {
            program: "/offline/claude",
            version: "2.1.353",
            stale: "2.1.352",
            model: "claude-sonnet-4-6",
            checked: true,
            workspace: &["TMPDIR"],
            account: &[
                ("HOME", "/offline/login"),
                ("CLAUDE_CONFIG_DIR", "/offline/config"),
            ],
            native: |answer| {
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,
                    "model":"claude-sonnet-4-6","structured_output":answer})
                .to_string()
            },
        },
        Provider::Echo => Fixture {
            program: "fixture-echo",
            version: "1.0.0",
            stale: "0.9.0",
            model: "fixture",
            checked: false,
            workspace: &[],
            account: &[],
            native: Value::to_string,
        },
    }
}

fn installation(provider: Provider) -> Installation {
    let f = fixture(provider);
    Installation::declared(provider, f.program, f.version)
}

fn launch(provider: Provider) -> Launch {
    let f = fixture(provider);
    let profile = Profile {
        provider,
        model: f.model.into(),
        options: Options::default(),
    };
    Launch {
        grant: provider,
        operator: profile.bind(&installation(provider)).unwrap(),
        ceiling: 12,
        login: login(),
    }
}

fn login() -> Login {
    Login {
        home: "/offline/login".into(),
        config: Some("/offline/config".into()),
    }
}

fn runtime(provider: Provider) -> Runtime {
    launch(provider).operator.runtime().unwrap()
}

/// Readable evidence from before Claude Code had a login check.
fn historical() -> Runtime {
    let mut saved = json!(runtime(Provider::Claude));
    saved["provider"]["policy"] = json!("restricted-print-v1");
    serde_json::from_value(saved).unwrap()
}

#[test]
fn every_registered_cli_binds_one_identity_and_one_policy() {
    for &provider in Provider::value_variants() {
        let f = fixture(provider);
        let info = provider.info();
        let launch = launch(provider);
        let runtime = runtime(provider);
        let live = runtime.live().unwrap();
        assert_eq!(live.provider, provider);
        assert_eq!((live.cli_version, live.model), (f.version, f.model));
        assert_eq!(runtime.name(), info.name);
        assert_eq!(json!(runtime)["runtime"], info.name);
        assert!(json!(launch.operator).get(info.name).is_some());
        assert!(runtime.valid() && launch.matches(&runtime, 12));

        // The text a person approves appears exactly when a check runs.
        let check = runtime.policy().unwrap().check();
        assert_eq!(check.is_some(), f.checked, "{}", info.name);
        assert_eq!(
            check.map(|c| c.disclosure),
            runtime.policy().unwrap().disclosure()
        );
        assert_eq!(live.login().contains("check"), f.checked);

        // Only the grant and the typed runtime identify a provider. Several
        // CLIs may accept one installation, so its format proves nothing.
        for &other in Provider::value_variants() {
            assert_eq!(launch.matches(&self::runtime(other), 12), provider == other);
            let borrowed = Launch {
                grant: other,
                ..launch.clone()
            };
            assert_eq!(borrowed.matches(&runtime, 12), provider == other);
        }
    }
}

#[test]
fn every_registered_cli_applies_its_own_installation_rules() {
    for &provider in Provider::value_variants() {
        let cli = installation(provider);
        assert!(cli.valid(provider), "{provider:?}");

        let stale = Installation {
            cli_version: fixture(provider).stale.into(),
            ..cli.clone()
        };
        let relative = Installation {
            executable: "bin/fixture-echo".into(),
            ..cli.clone()
        };
        let sandbox = Installation {
            sandbox: cli.sandbox.is_none().then(|| "read-only".into()),
            ..cli
        };

        for wrong in [stale, relative, sandbox] {
            assert!(!wrong.valid(provider), "{provider:?} accepted {wrong:?}");
        }
    }
}

#[test]
fn every_registered_cli_prepares_and_decodes_both_tasks() {
    let candidate = json!({"claim":"Keeps order.","source":"package main\n"});
    let answer = json!({"version":1,"answer":"yes"});

    for &provider in Provider::value_variants() {
        let f = fixture(provider);
        let launch = launch(provider);
        let mut obs = Observation::default();
        let native = (f.native)(&candidate);
        let proposal = launch.proposal(native.as_bytes(), b"", true, &mut obs);
        assert_eq!(proposal.unwrap().claim, "Keeps order.");
        let native = (f.native)(&answer);
        let message = launch.message(native.as_bytes(), b"", true, &mut obs);
        assert_eq!(message.unwrap(), answer.to_string());

        for task in TASKS {
            let [parent, dir] = [(); 2].map(|()| tempfile::tempdir().unwrap());
            let path = "/offline/bin".as_ref();
            let prepared = launch.prepare(parent.path(), dir.path(), path, task);

            let generate = match prepared.unwrap() {
                Invocation::Direct(command) => {
                    assert!(!f.checked);
                    command
                }
                Invocation::Checked(checked) => {
                    // Temporary files elsewhere would escape inspection.
                    assert!(f.checked && f.workspace.contains(&"TMPDIR"));
                    let check = &checked.preflight.command;
                    assert_eq!(check.get_program(), f.program);
                    let sent: Vec<_> = check.get_args().collect();
                    assert_eq!(sent, checked.preflight.check.arguments);
                    phases_share_all_but_their_directory(check, &checked.generate, f.workspace);
                    checked.generate
                }
            };

            assert_eq!(generate.get_program(), f.program);
            assert_eq!(generate.get_current_dir(), Some(dir.path()));
            let variables = variables(&generate);
            assert_eq!(variables["PATH"], "/offline/bin");

            for name in f.workspace {
                assert_eq!(variables[*name], dir.path(), "{name}");
            }

            for (name, value) in f.account {
                assert_eq!(variables[*name], *value, "{name}");
            }
        }
    }
}

fn variables(command: &Command) -> BTreeMap<&str, &OsStr> {
    command
        .get_envs()
        .map(|(key, value)| (key.to_str().unwrap(), value.unwrap()))
        .collect()
}

fn phases_share_all_but_their_directory(check: &Command, model: &Command, workspace: &[&str]) {
    let own = check.get_current_dir().unwrap();
    let other = model.get_current_dir().unwrap();
    assert!(!own.starts_with(other) && !other.starts_with(own));
    assert_eq!(fs::read_dir(own).unwrap().count(), 0);

    let (check, model) = (variables(check), variables(model));
    assert!(check.keys().eq(model.keys()));

    for (name, value) in &check {
        if workspace.contains(name) {
            assert_eq!((*value, model[name]), (own.as_os_str(), other.as_os_str()));
        } else {
            assert_eq!(*value, model[name], "{name}");
        }
    }
}

/// The adapter has nothing to say about the shape. Only the recorded policy
/// does, so neither mismatched combination can be requested.
#[test]
fn the_recorded_policy_alone_decides_whether_a_check_comes_first() {
    let login = login();
    let [parent, dir] = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let place = Place {
        login: &login,
        path: "/offline/bin".as_ref(),
        parent: parent.path(),
    };

    for (runtime, checked) in [
        (runtime(Provider::Codex), Some(false)),
        (runtime(Provider::Claude), Some(true)),
        (historical(), None),
        (Runtime::ScriptedOrdered {}, None),
    ] {
        for fault in ["", "environment", "turn"] {
            let adapter = Double::new(runtime.clone(), fault);

            // A failed part never turns a checked launch into a direct one.
            for task in TASKS {
                let shape = Invocation::prepare(&adapter, &place, dir.path(), task)
                    .ok()
                    .map(|made| matches!(made, Invocation::Checked(_)));
                assert_eq!(shape, checked.filter(|_| fault.is_empty()), "{fault}");
            }

            // The manual check needs no model command, and a direct CLI has
            // no check to offer.
            let alone = Preflight::prepare(&adapter, &place)
                .ok()
                .map(|check| check.is_some());
            let expected = checked.filter(|checked| !checked || fault != "environment");
            assert_eq!(alone, expected, "{fault}");
        }
    }
}

#[test]
fn earlier_claude_evidence_is_readable_and_cannot_launch() {
    let old = historical();
    assert!(old.valid());
    assert!(old.policy().is_none());
    assert!(!launch(Provider::Claude).matches(&old, 12));
    assert_eq!(old.evidence_version(), 5);
}

/// One checked call through the real workspace and supervisor. Returns the
/// processes that ran, whether the owner was asked to send, and the reply.
fn checked_call(
    status: &str,
    config: Option<&str>,
    allowed: bool,
) -> (Vec<String>, bool, ReadOnlyReply) {
    let root = tempfile::tempdir().unwrap();
    let program = root.path().join("claude");
    let answer = (fixture(Provider::Claude).native)(&json!({"kind":"answer"}));
    fs::write(
        &program,
        format!(
            r#"#!/bin/sh
case "$*" in
    *"auth status --json") echo check >> "${{0%/*}}/calls"; echo '{status}' ;;
    *) echo model >> "${{0%/*}}/calls"; echo '{answer}' ;;
esac
"#
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();

    let mut launch = json!(launch(Provider::Claude));
    launch["operator"]["claude"]["executable"] = json!(program);
    launch["login"] = json!({"home":root.path(),"config":config});
    let launch: Launch = serde_json::from_value(launch).unwrap();
    let cancel = AtomicBool::new(false);
    let mut asked = false;

    let child = ReadOnlyWorkspace::prepare(
        &launch,
        root.path().as_os_str(),
        &cancel,
        Instant::now() + Duration::from_secs(20),
        SCHEMA,
    )
    .map_err(Status::from)
    .and_then(|workspace| workspace.start(&json!({"role":"ask"})));

    let reply = ReadOnlyReply::collect(child, "claude-sonnet-4-6", &launch, || {
        asked = true;
        allowed.then_some(()).ok_or(Status::Cancelled)
    })
    .unwrap();

    let calls = fs::read_to_string(root.path().join("calls")).unwrap_or_default();
    (calls.lines().map(str::to_owned).collect(), asked, reply)
}

#[test]
fn no_model_process_starts_without_a_confirmed_check_and_the_owner() {
    let yes = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro"}"#;

    // A NUL byte in its environment keeps the check itself from starting.
    let (calls, asked, reply) = checked_call(yes, Some("/offline/\0"), true);
    assert_eq!((calls.len(), asked), (0, false));
    assert_eq!(reply.preflight_confirmed, None);
    assert_eq!(reply.message, Err(FailureKind::Launch));

    let (calls, asked, reply) = checked_call("{}", None, true);
    assert_eq!((calls, asked), (vec!["check".into()], false));
    assert_eq!(reply.preflight_confirmed, Some(false));
    assert_eq!(reply.message, Err(FailureKind::Unauthenticated));

    let (calls, asked, reply) = checked_call(yes, None, false);
    assert_eq!((calls, asked), (vec!["check".into()], true));
    assert_eq!(reply.preflight_confirmed, Some(true));
    assert_eq!(reply.message, Err(FailureKind::Launch));

    let (calls, asked, reply) = checked_call(yes, None, true);
    assert_eq!((calls, asked), (vec!["check".into(), "model".into()], true));
    assert_eq!(reply.preflight_confirmed, Some(true));
    assert_eq!(reply.message, Ok(r#"{"kind":"answer"}"#.into()));
}
