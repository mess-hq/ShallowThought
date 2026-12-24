//! Every option that an adapter declares, against the command it prepares.

use super::*;
use crate::experiment::worker::Setting;

const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// One option, by its key, with the values that one exact model takes.
type Choice = (&'static str, &'static [&'static str]);

const REASONING: Choice = ("reasoning_effort", &["low", "medium", "high"]);
const FOUR: Choice = ("effort", &["low", "medium", "high", "max"]);

/// What each exact model takes, stated apart from the adapter.
const SUPPORTED: [(Provider, &str, &[Choice]); 11] = [
    (Provider::Codex, "test-model", &[REASONING]),
    (Provider::Codex, "claude-fable-5", &[REASONING]),
    (Provider::Claude, "claude-sonnet-4-6", &[FOUR]),
    (Provider::Claude, "claude-opus-4-6", &[FOUR]),
    (Provider::Claude, "claude-fable-5", &[("effort", &LEVELS)]),
    // Close to a confirmed ID is not confirmed.
    (Provider::Claude, "claude-fable-5-2", &[]),
    (Provider::Claude, "claude-fable-5-20260101", &[]),
    (Provider::Claude, "claude-opus-4-7", &[]),
    (Provider::Claude, "claude-sonnet-4", &[]),
    (Provider::Claude, "claude-haiku-4-5", &[]),
    (Provider::Echo, "fixture", &[]),
];

fn profile(provider: Provider, model: &str, options: &Value) -> Result<Profile, serde_json::Error> {
    serde_json::from_value(json!({"provider":provider,"model":model,"options":options}))
}

fn bound(profile: &Profile) -> Launch {
    Launch {
        operator: profile.bind(&installation(profile.provider)).unwrap(),
        ..launch(profile.provider)
    }
}

/// The login check, if any, and the model command.
fn commands(launch: &Launch, task: Task<'_>) -> (Vec<String>, Vec<String>) {
    let [parent, dir] = [(); 2].map(|()| tempfile::tempdir().unwrap());
    let path = "/offline/bin".as_ref();

    let text = |command: &Command| {
        command
            .get_args()
            .map(|arg| arg.to_str().unwrap().to_owned())
            .collect()
    };

    match launch
        .prepare(parent.path(), dir.path(), path, task)
        .unwrap()
    {
        Invocation::Direct(command) => (vec![], text(&command)),
        Invocation::Checked(checked) => (text(&checked.preflight.command), text(&checked.generate)),
    }
}

/// How a CLI receives one value. Nothing else may differ.
fn native(key: &str, value: &str) -> [String; 2] {
    match key {
        "reasoning_effort" => ["-c".into(), format!("model_reasoning_effort=\"{value}\"")],
        "effort" => ["--effort".into(), value.into()],
        _ => panic!("state how {key} reaches its CLI"),
    }
}

/// Every word that some model takes for this key, and every effort word. An
/// option with its own words is then tried on the models that lack them.
fn stated_anywhere(key: &str) -> Vec<&'static str> {
    let stated = SUPPORTED.iter().flat_map(|(_, _, choices)| *choices);
    let own = stated.filter(|(name, _)| *name == key);
    own.flat_map(|(_, all)| *all)
        .copied()
        .chain(LEVELS)
        .collect()
}

#[test]
fn an_exact_model_takes_only_its_confirmed_values() {
    for (provider, model, choices) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();
        assert!(plain.valid() && plain.options.empty(), "{model}");
        let offered: Vec<_> = plain
            .settings()
            .map(|setting| (setting.key, (setting.choices)(model)))
            .collect();
        let stated: Vec<_> = choices
            .iter()
            .map(|(key, all)| (*key, all.to_vec()))
            .collect();
        assert_eq!(offered, stated, "{model}");

        for setting in provider.info().options {
            let known = choices.iter().find(|(key, _)| *key == setting.key);

            for value in stated_anywhere(setting.key) {
                let taken = plain.with(setting, Some(value)).is_some();
                let stated = known.is_some_and(|(_, all)| all.contains(&value));
                assert_eq!(taken, stated, "{model} {} {value}", setting.key);
            }
        }
    }
}

/// Setup gives N, M, C and T to every profile. A clash hides an option.
#[test]
fn every_option_of_one_cli_has_its_own_key_and_letter() {
    for provider in [Provider::Codex, Provider::Claude, Provider::Echo] {
        let mut seen: Vec<_> = ["n", "m", "c", "t"].to_vec();

        for setting in provider.info().options {
            assert!(!seen.contains(&setting.letter), "{}", setting.key);
            assert!(!seen.contains(&setting.key), "{}", setting.key);
            seen.extend([setting.letter, setting.key]);
        }
    }
}

/// Every value of every option reaches the command and the text that a
/// person approves. A field that one layer forgets fails here.
#[test]
fn each_confirmed_value_is_shown_and_adds_one_pair_to_the_model_command_alone() {
    for (provider, model, _) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();

        for setting in plain.settings() {
            for value in (setting.choices)(model) {
                sends(&plain, setting, value);
            }
        }
    }
}

fn sends(plain: &Profile, setting: &Setting, value: &str) {
    let options = json!({setting.key: value});
    let chosen = plain.with(setting, Some(value)).unwrap();
    assert!(chosen.valid(), "{options}");
    assert_eq!(json!(chosen)["options"], options);
    assert_eq!(
        chosen,
        profile(plain.provider, &plain.model, &options).unwrap()
    );
    assert_eq!(chosen.with(setting, None).as_ref(), Some(plain));

    let runtime = bound(&chosen).operator.runtime().unwrap();
    assert_eq!(runtime.description(), chosen.describe());
    assert!(chosen.describe().ends_with(value), "{options}");

    for task in TASKS {
        let before = commands(&bound(plain), task);
        let after = commands(&bound(&chosen), task);
        assert_eq!(before.0, after.0, "the login check changed");
        assert_added(&before.1, &after.1, &native(setting.key, value));
    }
}

/// Removing the one pair gives back the exact option-free arguments.
fn assert_added(before: &[String], after: &[String], pair: &[String; 2]) {
    let found: Vec<_> = (0..after.len() - 1)
        .filter(|&i| after[i..i + 2] == *pair)
        .collect();
    assert_eq!(found.len(), 1, "{after:?}");
    let mut rest = after.to_vec();
    rest.drain(found[0]..found[0] + 2);
    assert_eq!(rest, before);
    assert!(
        before.iter().all(|arg| !arg.contains("effort")),
        "{before:?}"
    );
}

#[test]
fn a_loose_or_foreign_option_never_becomes_a_profile() {
    for (provider, model, options) in [
        (
            Provider::Claude,
            "claude-fable-5",
            json!({"effort":"ultracode"}),
        ),
        (Provider::Claude, "claude-fable-5", json!({"effort":"High"})),
        (Provider::Claude, "claude-fable-5", json!({"effort":3})),
        (
            Provider::Claude,
            "claude-fable-5",
            json!({"effort":["high"]}),
        ),
        (Provider::Claude, "claude-fable-5", json!({"level":"high"})),
        (
            Provider::Claude,
            "claude-fable-5",
            json!({"effort":"high","args":["--effort"]}),
        ),
        (Provider::Claude, "claude-fable-5", json!("high")),
        (
            Provider::Codex,
            "test-model",
            json!({"reasoning_effort":"xhigh"}),
        ),
        (
            Provider::Codex,
            "test-model",
            json!({"reasoning_effort":"max"}),
        ),
    ] {
        assert!(profile(provider, model, &options).is_err(), "{options}");
    }

    let twice = r#"{"provider":"claude","model":"claude-fable-5","options":{"effort":"low","effort":"low"}}"#;
    assert!(serde_json::from_str::<Profile>(twice).is_err());

    // These decode, since both keys exist. Each belongs to one CLI only.
    for (provider, model, options) in [
        (Provider::Codex, "test-model", json!({"effort":"high"})),
        (
            Provider::Codex,
            "test-model",
            json!({"reasoning_effort":"high","effort":"high"}),
        ),
        (
            Provider::Claude,
            "claude-fable-5",
            json!({"reasoning_effort":"high"}),
        ),
        (
            Provider::Claude,
            "claude-fable-5",
            json!({"reasoning_effort":"high","effort":"high"}),
        ),
        (
            Provider::Claude,
            "claude-opus-4-6",
            json!({"effort":"xhigh"}),
        ),
        (Provider::Claude, "claude-opus-4-7", json!({"effort":"low"})),
        (Provider::Echo, "fixture", json!({"effort":"low"})),
    ] {
        let wrong = profile(provider, model, &options).unwrap();
        assert!(!wrong.valid(), "{options}");
        assert!(wrong.bind(&installation(provider)).is_err(), "{options}");
    }
}

/// A launch names the whole typed selection. No digest takes part here.
#[test]
fn a_launch_matches_only_the_runtime_with_its_own_option() {
    for (provider, model, _) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();
        let chosen = plain.settings().flat_map(|setting| {
            let values = (setting.choices)(model).into_iter();
            values.map(|value| plain.with(setting, Some(value)).unwrap())
        });
        let all: Vec<_> = [plain.clone()]
            .into_iter()
            .chain(chosen)
            .map(|profile| bound(&profile))
            .collect();

        for launch in &all {
            let matching = all.iter().filter(|other| {
                let runtime = other.operator.runtime().unwrap();
                launch.matches(&runtime, 12)
            });
            assert_eq!(matching.count(), 1, "{model}");
            assert!(launch.matches(&launch.operator.runtime().unwrap(), 12));
        }
    }
}

/// Saved settings have their own check, because evidence outlives a profile.
/// It has to refuse the same pairs, whoever wrote the record.
#[test]
fn saved_settings_accept_exactly_the_confirmed_values() {
    for (provider, model, choices) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();
        let runtime = json!(bound(&plain).operator.runtime().unwrap());

        for setting in provider.info().options {
            let known = choices.iter().find(|(key, _)| *key == setting.key);

            for value in stated_anywhere(setting.key) {
                let mut edited = runtime.clone();
                let mut tables = edited.as_object_mut().unwrap().values_mut();
                let settings = tables.find_map(Value::as_object_mut).unwrap();
                settings.insert(setting.key.into(), json!(value));

                let accepted = serde_json::from_value(edited).is_ok_and(|r: Runtime| r.valid());
                let stated = known.is_some_and(|(_, all)| all.contains(&value));
                assert_eq!(accepted, stated, "{model} {} {value}", setting.key);
            }
        }
    }
}

#[test]
fn saved_settings_accept_an_effort_only_as_the_current_policy_could_send_it() {
    let chosen = profile(
        Provider::Claude,
        "claude-sonnet-4-6",
        &json!({"effort":"max"}),
    )
    .unwrap();
    let runtime = bound(&chosen).operator.runtime().unwrap();
    assert!(runtime.valid());
    assert_eq!(json!(runtime)["provider"]["effort"], "max");
    assert_eq!(
        runtime.description(),
        "Claude Code · claude-sonnet-4-6 · requested effort max"
    );

    for (field, value) in [
        ("policy", "restricted-print-v1"),
        ("model", "claude-opus-4-7"),
        ("effort", "xhigh"),
    ] {
        let mut edited = json!(runtime);
        edited["provider"][field] = json!(value);
        let edited: Runtime = serde_json::from_value(edited).unwrap();
        assert!(!edited.valid(), "{field}");
        assert!(edited.research().is_none(), "{field}");
    }

    for value in [
        json!("ultracode"),
        json!("default"),
        json!(1),
        json!(null),
        json!({"max": null}),
    ] {
        let mut edited = json!(runtime);
        edited["provider"]["effort"] = value;
        assert!(serde_json::from_value::<Runtime>(edited).is_err());
    }
}
