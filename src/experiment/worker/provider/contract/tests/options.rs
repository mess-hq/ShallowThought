//! Every option that an adapter declares, against the command it prepares.

use super::*;

const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The levels that each exact model takes, stated apart from the adapter.
const SUPPORTED: [(Provider, &str, &[&str]); 11] = [
    (Provider::Codex, "test-model", &["low", "medium", "high"]),
    (
        Provider::Codex,
        "claude-fable-5",
        &["low", "medium", "high"],
    ),
    (
        Provider::Claude,
        "claude-sonnet-4-6",
        &["low", "medium", "high", "max"],
    ),
    (
        Provider::Claude,
        "claude-opus-4-6",
        &["low", "medium", "high", "max"],
    ),
    (Provider::Claude, "claude-fable-5", &LEVELS),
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

/// How each CLI receives one level. Nothing else may differ.
fn native(provider: Provider, level: &str) -> [String; 2] {
    match provider {
        Provider::Codex => ["-c".into(), format!("model_reasoning_effort=\"{level}\"")],
        _ => ["--effort".into(), level.into()],
    }
}

#[test]
fn an_exact_model_takes_only_its_confirmed_levels() {
    for (provider, model, levels) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();
        assert!(plain.valid() && plain.options.empty(), "{model}");
        let offered: Vec<_> = plain.settings().map(|s| (s.choices)(model)).collect();

        let expected = if levels.is_empty() {
            vec![]
        } else {
            vec![levels]
        };

        assert_eq!(offered, expected, "{model}");

        for setting in provider.info().options {
            let taken = LEVELS.map(|level| plain.with(setting, Some(level)).is_some());
            assert_eq!(
                taken,
                LEVELS.map(|level| levels.contains(&level)),
                "{model}"
            );
        }
    }
}

#[test]
fn each_confirmed_level_adds_one_pair_to_the_model_command_alone() {
    for (provider, model, levels) in SUPPORTED {
        let plain = profile(provider, model, &json!({})).unwrap();

        for &level in levels {
            sends(&plain, level);
        }
    }
}

fn sends(plain: &Profile, level: &str) {
    let setting = plain.settings().next().unwrap();
    let options = json!({setting.key: level});
    let chosen = plain.with(setting, Some(level)).unwrap();
    assert!(chosen.valid(), "{options}");
    assert_eq!(json!(chosen)["options"], options);
    assert_eq!(
        chosen,
        profile(plain.provider, &plain.model, &options).unwrap()
    );
    assert_eq!(chosen.with(setting, None).as_ref(), Some(plain));

    for task in TASKS {
        let before = commands(&bound(plain), task);
        let after = commands(&bound(&chosen), task);
        assert_eq!(before.0, after.0, "the login check changed");
        assert_added(&before.1, &after.1, &native(plain.provider, level));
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
    for (provider, model, _) in SUPPORTED.into_iter().filter(|(_, _, l)| !l.is_empty()) {
        let plain = profile(provider, model, &json!({})).unwrap();
        let setting = plain.settings().next().unwrap();
        let all: Vec<_> = [None, Some("low"), Some("high")]
            .into_iter()
            .map(|level| bound(&plain.with(setting, level).unwrap()))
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

    for value in [json!("ultracode"), json!("default"), json!(1)] {
        let mut edited = json!(runtime);
        edited["provider"]["effort"] = value;
        assert!(serde_json::from_value::<Runtime>(edited).is_err());
    }
}
