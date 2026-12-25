//! Guided setup with scripted answers and a PATH that holds only files this
//! test wrote. None of them could run.

use super::*;
use crate::experiment::definition::agents::Setup;

const SHARED: &str = "version = 1\nkind = 'question'\nquestion = 'Why?'\n[roles]\nplanner = 'codex-sol'\n\
                      [agents.codex-sol]\nprovider = 'codex'\nmodel = 'pinned-model'\n";

impl Lab {
    fn program(&self, dir: &str, name: &str) -> String {
        let dir = self.path(dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        fs::write(&file, "never run").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        file.to_str().unwrap().to_owned()
    }

    fn settings(&self) -> Option<String> {
        fs::read_to_string(self.path("home/environment.toml")).ok()
    }

    fn write(&self, text: &str) {
        fs::write(self.path("home/environment.toml"), text).unwrap();
    }

    fn configure(&self, moves: Vec<Move<'_>>) -> (String, Result<(), Error>) {
        let mut out = Vec::new();
        let cancel = AtomicBool::new(false);
        let input = Input::new(Script(moves.into()));
        let ended = Session::new(input, &mut out, &self.runs, self.setting(1), &cancel).run_setup();
        (String::from_utf8(out).unwrap(), ended)
    }

    fn set_up(&self, lines: &[&str]) -> String {
        let (text, ended) = self.configure(typed(lines));
        ended.unwrap();
        text
    }
}

fn contains(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "{part}\n---\n{text}");
    }
}

#[test]
fn a_first_question_reaches_its_disclosure_without_being_retyped() {
    let lab = Lab::new();
    let codex = lab.program("bin", "codex");
    let text = lab.type_in(&[
        SWEEP,
        "g",
        "b",
        "1",
        "0.179.0",
        "gpt-6.2-sol",
        "y",
        "not the code",
        "q",
    ]);
    contains(
        &text,
        &[
            "No planning agent yet. Your question is saved.",
            &format!("Found Codex at {codex}\n"),
            "Planner       codex-sol · Codex · gpt-6.2-sol · cost unknown",
            "Reviewer      Follows planner in a fresh process",
            "Limit         300 seconds shared",
            "Not checked   CLI version, sign-in, model access and billing",
            "Defaults saved. Nothing sent.",
            "to allow this planning request",
            "Planning cancelled",
        ],
    );
    assert!(!text.contains("would still stop"), "{text}");
    assert_eq!(lab.only().brief.question(), SWEEP);
    assert_eq!(lab.only().revision, 1);
    assert!(!lab.path("home/daemon.sock").exists());

    // The next question goes straight to its disclosure.
    let next = lab.type_in(&[FERRET, "g", "b", "", "q"]);
    contains(&next, &["to allow this planning request"]);
    assert!(!next.contains("Set up an agent") && !next.contains("CLI version"));
}

#[test]
fn leaving_at_any_prompt_saves_nothing_and_keeps_the_question() {
    let lab = Lab::new();
    lab.program("bin", "codex");
    lab.type_in(&["Why?", "q"]);
    let draft = lab.only();
    let answers = ["1", "0.179.0", "gpt-6.2-sol"];

    for count in 0..=answers.len() {
        for last in ["", "q"] {
            let mut lines = vec![&*draft.id, "g", "b"];
            lines.extend(&answers[..count]);
            lines.push(last);
            let text = lab.type_in(&lines);
            assert!(!text.contains("to allow"), "{text}");
            assert_eq!((lab.settings(), lab.only()), (None, draft.clone()));
        }
    }

    // Input that ends inside the last answer never counts as one.
    let mut moves = typed(&[&draft.id, "g", "b", "1", "0.179.0", "gpt-6.2-sol"]);
    moves.push(Move::Type("y".into()));
    lab.play(None, moves);
    assert_eq!(lab.settings(), None);
    contains(
        &lab.type_in(&[&draft.id, "g", "b", "1", "0.179.0", "gpt-6.2-sol", "y", "q"]),
        &["Defaults saved", "to allow this planning request"],
    );
}

#[test]
fn direct_setup_needs_no_home_and_ends_after_the_save() {
    let lab = Lab::new();
    lab.program("bin", "codex");
    assert!(
        lab.set_up(&["0.179.0", ""])
            .ends_with("No settings saved.\n")
    );
    assert!(lab.set_up(&["0.179.0"]).ends_with("No settings saved.\n"));
    assert!(!lab.path("home").exists());

    let text = lab.set_up(&[
        "codex-cli 0.179.0",
        "0.179.0",
        "--model",
        "gpt-6.2-sol",
        "y",
    ]);
    contains(&text, &["That version is not supported", "not a model ID"]);
    assert!(text.ends_with("Defaults saved. Nothing sent.\n"), "{text}");
    let saved = lab.settings().unwrap();

    // Valid entries are reused, and the same settings are not rewritten.
    let text = lab.set_up(&["y"]);
    assert!(!text.contains("CLI version ›") && !text.contains("may expire"));
    assert!(text.ends_with("Nothing changed. Nothing written or sent.\n"));
    assert_eq!(lab.settings().unwrap(), saved);
    assert!(!lab.path("home/drafts.sqlite3").exists());
}

#[test]
fn several_or_no_installations_always_need_a_choice() {
    let lab = Lab::new();
    let none = lab.set_up(&["p", "codex", "/no/such/file", "", "q"]);
    contains(
        &none,
        &[
            "No supported CLI on PATH (codex, claude",
            "not an absolute path to a file you can run",
        ],
    );
    assert_eq!(none.matches("not an absolute path").count(), 2);

    let odd = lab.program("elsewhere", "codex-nightly");
    let text = lab.set_up(&["p", &odd, "1", "0.179.0", "gpt-6.2-sol", "y"]);
    contains(
        &text,
        &["Which CLI is it?", &format!("Found Codex at {odd}")],
    );
    assert!(lab.settings().unwrap().contains(&odd));

    // A lost installation is named. Even the only other one is not assumed.
    fs::remove_file(&odd).unwrap();
    let other = lab.program("bin", "codex");
    let before = lab.settings();
    let text = lab.set_up(&[""]);
    contains(&text, &[&format!("[1] Codex at {other}")]);
    assert!(!text.contains("CLI version ›"), "{text}");
    let claude = lab.program("bin", "claude");
    let text = lab.set_up(&[""]);
    contains(
        &text,
        &[
            &format!("configured at {odd}, which is missing"),
            &format!("[1] Codex at {other}"),
            &format!("[2] Claude Code at {claude}"),
        ],
    );
    assert_eq!(lab.settings(), before);
    let text = lab.set_up(&["1", "0.180.0", "y"]);
    contains(
        &text,
        &[
            &format!("0.179.0 at {odd} → 0.180.0 at {other}"),
            "Also affects codex-sol (planner, reviewer)",
            "Open previews may expire and pending calls may stop.",
        ],
    );
    assert!(lab.settings().unwrap().contains("gpt-6.2-sol"));
}

#[test]
fn setup_offers_only_the_levels_confirmed_for_the_exact_model() {
    let lab = Lab::new();
    lab.program("bin", "claude");
    let text = lab.set_up(&[
        "2.1.353",
        "claude-sonnet-4-6",
        "a",
        "4",
        "1",
        "e",
        "xhigh", // Not for this model.
        "4",
        "1",
        "e",
        "max",
        "4",
        "1",
        "c",
        "low",
        "4",
        "1",
        "e",
        "", // Keeps the level and its rating.
        "",
        "y",
    ]);
    contains(
        &text,
        &[
            "[E] Effort",
            "Type low, medium, high, max or default.",
            "Not changed. That is not one of the choices.",
            "requested effort max · cost low",
            "Defaults saved.",
        ],
    );
    assert!(!text.contains("Reasoning effort") && !text.contains("xhigh, max"));
    let saved = lab.settings().unwrap();
    assert!(saved.contains(r#"effort = "max""#), "{saved}");

    // Fable has one more level. Haiku has no confirmed one, so the set level
    // blocks the change until a person clears it.
    let text = lab.set_up(&["a", "4", "1", "m", "claude-haiku-4-5", "", "y"]);
    contains(
        &text,
        &[
            "claude-haiku-4-5 is not confirmed for effort max.",
            "First choose Effort and type default to clear it, then change the model",
            "Nothing changed",
        ],
    );
    assert_eq!(lab.settings().unwrap(), saved);
    let text = lab.set_up(&[
        "a",
        "4",
        "1",
        "m",
        "claude-fable-5",
        "4",
        "1",
        "e",
        "default",
        "4",
        "1",
        "m",
        "claude-haiku-4-5",
        "4",
        "1",
        "e", // No longer offered, so it only goes back.
        "",
        "y",
    ]);
    contains(&text, &["Type low, medium, high, xhigh, max or default."]);
    let menu = text.rsplit("[M] Model ID").next().unwrap();
    assert!(!menu.contains("[E] Effort"), "{menu}");
    let cleared = lab.settings().unwrap();
    assert!(cleared.contains("claude-haiku-4-5"), "{cleared}");
    assert!(!cleared.contains("options") && !cleared.contains("default"));
}

#[test]
fn options_reach_one_reviewed_save() {
    let lab = Lab::new();
    lab.program("bin", "codex");
    lab.program("bin", "claude");
    let text = lab.set_up(&[
        "1",
        "0.179.0",
        "gpt-6.2-sol", // The planner.
        "a",
        "4",
        "1",
        "n",
        "daily", // Its name.
        "4",
        "daily",
        "r",
        "high", // Its effort.
        "4",
        "daily",
        "c",
        "low",
        "4",
        "daily",
        "t",
        "Quick checks.", // Its note.
        "3",
        "claude", // Not a listed answer, so nothing is added.
        "7",
        "2",
        "2.1.353", // The second CLI. Now both can be reused.
        "3",
        "2",
        "claude-fable-5", // A spare agent.
        "3",
        "1",
        "gpt-6.3-astra", // Another one.
        "2",
        "daily", // Pin the reviewer by name.
        "5",
        "301",
        "5",
        "120", // Only a shorter limit is possible.
        "6",
        "research",
        "claude-fable codex-astra",
        "2",
        "",
        "y",
    ]);
    contains(
        &text,
        &[
            "daily · Codex · gpt-6.2-sol · reasoning effort high · cost low · Quick checks.",
            "claude-fable is in the catalog. No role uses it yet.",
            "Not changed.",
            "Reviewer      daily · ",
            "Research pool research · claude-fable, codex-astra · up to 2 at once",
            "Limit         120 seconds shared",
            "Also saved    codex-astra · Codex · gpt-6.3-astra · cost unknown",
            "Defaults saved.",
        ],
    );
    let setup = Setup::open(&lab.path("home")).unwrap();
    assert_eq!(setup.names(), ["claude-fable", "codex-astra", "daily"]);
    assert_eq!(setup.reviewer(), Some("daily"));

    // Following again is a real change, and a planner change respects a pin.
    let text = lab.set_up(&["a", "1", "codex-astra", "", ""]);
    contains(
        &text,
        &["Planner · daily → codex-astra", "Reviewer      daily"],
    );
    let text = lab.set_up(&["a", "2", "f", "", "y"]);
    contains(&text, &["Reviewer · daily → follows planner"]);
}

#[test]
fn unusable_settings_are_explained_and_left_alone() {
    let lab = Lab::new();
    lab.program("bin", "codex");
    lab.type_in(&["Why?", "q"]);
    let id = lab.only().id;
    let legacy = "version = 1\n[codex]\nmodel = 'SECRET'\n";
    lab.write(legacy);
    let (_, ended) = lab.configure(typed(&["y"]));
    let error = ended.unwrap_err().to_string();
    contains(&error, &["codex", "never replaces settings it cannot use"]);
    let text = lab.type_in(&[&id, "g", "b", "q"]);
    contains(&text, &["Planning unavailable"]);
    assert!(!text.contains("Set up an agent"), "{text}");
    assert!(!error.contains("SECRET") && !text.contains("SECRET"));
    assert_eq!(lab.settings().unwrap(), legacy);
}

#[test]
fn a_missing_profile_is_offered_but_a_pinned_one_needs_a_choice() {
    let lab = Lab::new();
    let codex = lab.program("bin", "codex");
    lab.type_in(&["Why?", "q"]);
    lab.write("version = 1\n");
    let text = lab.type_in(&[&lab.only().id, "g", "b", "", "q"]);
    contains(
        &text,
        &["No planning agent can start here. Planner needs a profile."],
    );

    // The draft pins a model. Setup supplies the CLI and takes the name
    // away from no one.
    fs::remove_file(lab.path("home/environment.toml")).unwrap();
    fs::write(lab.path("sweep/shared.toml"), SHARED).unwrap();
    let text = lab.type_in(&[
        "/open shared.toml",
        "g",
        "b",
        "1",
        "0.179.0",
        "gpt-6.2-sol",
        "y",
        "",
        "q",
    ]);
    contains(&text, &["Planner       codex-sol-2 · Codex · gpt-6.2-sol"]);
    let disclosed = text.split_once("Defaults saved").unwrap().1;
    contains(
        disclosed,
        &["pinned-model", "to allow this planning request"],
    );

    fs::remove_file(codex).unwrap();
    let text = lab.type_in(&["/open shared.toml", "g", "b", "q"]);
    contains(&text, &["codex-sol", "unavailable", "Run tho setup"]);
    assert!(!text.contains("Set up an agent"), "{text}");
}

#[test]
fn whatever_another_terminal_changed_is_shown_before_a_new_preview() {
    let answers = ["1", "0.179.0", "gpt-6.2-sol"];

    let start = |lab: &Lab| {
        lab.program("bin", "codex");
        lab.type_in(&["Why?", "q"]);
        let mut moves = typed(&[&lab.only().id, "g", "b"]);
        moves.extend(typed(&answers));
        moves
    };

    // A newer question. The old words never reach a disclosure.
    let lab = Lab::new();
    let mut moves = start(&lab);
    moves.push(Move::Meanwhile(Box::new(|| {
        lab.type_in(&[&lab.only().id, "e", "Why now?", "q"]);
    })));
    moves.extend(typed(&["y", "l", "g", "b", "", "q"]));
    let text = lab.play(None, moves);
    let after = text.split_once("Defaults saved").unwrap().1;
    contains(after, &["Type L to reload"]);
    let (stale, loaded) = after.split_once("Newer version loaded").unwrap();
    assert!(!stale.contains("to allow"), "{stale}");
    contains(loaded, &["Why now?", "to allow this planning request"]);

    // Another first file. It wins, and its agents are shown as a choice.
    let lab = Lab::new();
    let mut moves = start(&lab);
    moves.push(Move::Meanwhile(Box::new(|| {
        lab.set_up(&["0.179.0", "gpt-6.3-astra", "y"]);
    })));
    moves.extend(typed(&["y", "", "", "q"]));
    let text = lab.play(None, moves);
    let after = text.split_once("Preview again").unwrap().1;
    let (choices, preview) = after.split_once("[1] Change planner").unwrap();
    contains(choices, &["codex-astra"]);
    contains(preview, &["codex-astra", "to allow this planning request"]);
    assert!(!lab.settings().unwrap().contains("gpt-6.2-sol"));
}
