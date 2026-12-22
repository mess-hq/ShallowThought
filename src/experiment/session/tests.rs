//! Whole conversations with scripted input, a disposable home and no
//! terminal. The real binary and pseudo-terminals are in tests/session.rs.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use super::super::service::input::{Chunk, LINE_LIMIT};
use super::*;

const SWEEP: &str = "Investigate https://github.com/ziflex/sweep/issues/92";
const FERRET: &str = "How can I improve memory consumption in Ferret scripts?";
const RUN: &str = "run-0123456789abcdef0123456789abcdef";

enum Move<'a> {
    /// One read, exactly as it arrives.
    Type(String),
    /// Something else happens on the machine before the next read.
    Meanwhile(Box<dyn FnOnce() + 'a>),
}

struct Script<'a>(VecDeque<Move<'a>>);

impl Source for Script<'_> {
    fn read(&mut self, buf: &mut [u8], _: Duration) -> io::Result<Chunk> {
        loop {
            match self.0.pop_front() {
                None => return Ok(Chunk::Closed),
                Some(Move::Meanwhile(act)) => act(),
                Some(Move::Type(mut text)) => {
                    let rest = text.split_off(text.len().min(buf.len()));
                    buf[..text.len()].copy_from_slice(text.as_bytes());

                    if !rest.is_empty() {
                        self.0.push_front(Move::Type(rest));
                    }

                    return Ok(Chunk::Bytes(text.len()));
                }
            }
        }
    }

    fn discard(&mut self) -> io::Result<bool> {
        Ok(false)
    }
}

fn typed<'a>(lines: &[&str]) -> Vec<Move<'a>> {
    lines
        .iter()
        .map(|line| Move::Type(format!("{line}\n")))
        .collect()
}

/// Stands in for the service. It records what a session asked of it.
#[derive(Default)]
struct Fake {
    broken: bool,
    calls: RefCell<Vec<String>>,
}

impl Runs for &Fake {
    fn recent(&self) -> Result<Option<String>, Error> {
        if self.broken {
            return Err(invalid("owner did not respond"));
        }

        Ok(Some(format!("Recent experiments\n{RUN}  finished")))
    }

    fn check(&self, id: &str) -> Result<(), Error> {
        if id != RUN {
            return Err(invalid("unknown managed run ID. Use tho list"));
        }

        Ok(())
    }

    fn attach<S: Source>(
        &self,
        id: &str,
        _: &mut Input<S>,
        out: &mut impl Write,
        _: &AtomicBool,
    ) -> Result<(), Error> {
        self.calls.borrow_mut().push(id.into());
        writeln!(out, "attached")?;
        Ok(())
    }
}

struct Lab {
    root: tempfile::TempDir,
    runs: Fake,
}

impl Lab {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("sweep")).unwrap();
        Self {
            root,
            runs: Fake::default(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn drafts(&self) -> Drafts {
        Drafts::new(self.path("home"))
    }

    fn only(&self) -> Draft {
        let mut drafts = self.drafts().recent(9).unwrap();
        assert_eq!(drafts.len(), 1);
        drafts.remove(0)
    }

    fn setting(&self, draw: u64) -> Setting {
        Setting {
            home: self.path("home"),
            place: Place::at(Some(self.path("sweep"))),
            draw,
        }
    }

    fn play(&self, question: Option<&str>, moves: Vec<Move<'_>>) -> String {
        self.greeted(1, question, moves)
    }

    fn greeted(&self, draw: u64, question: Option<&str>, moves: Vec<Move<'_>>) -> String {
        let mut out = Vec::new();
        let cancel = AtomicBool::new(false);
        let input = Input::new(Script(moves.into()));
        Session::new(input, &mut out, &self.runs, self.setting(draw), &cancel)
            .run(question)
            .unwrap();
        String::from_utf8(out).unwrap()
    }

    fn type_in(&self, lines: &[&str]) -> String {
        self.play(None, typed(lines))
    }
}

#[test]
fn a_question_is_refined_kept_and_reopened_without_touching_a_run() {
    let lab = Lab::new();
    let text = lab.type_in(&[
        SWEEP,
        "c",
        "Preserve filesystem checks.",
        "C",
        "Focus on Linux summary scans.",
        "r",
        "",
        "",
    ]);
    let draft = lab.only();
    assert_eq!(draft.brief.question(), SWEEP);
    assert_eq!(
        draft.brief.context(),
        Some("Preserve filesystem checks.\nFocus on Linux summary scans.")
    );
    assert!(draft.brief.review_required());

    for expected in [
        "Working in sweep",
        &*format!("Draft saved locally · {}", draft.id),
        "No research has started.",
        "Requested before experiments. Nothing has been approved.",
        "Save a reusable copy as well?",
        &*format!("Draft kept private · {}", draft.id),
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }

    let again = lab.type_in(&[&draft.id, "r", "w", "Only Linux.", "e", FERRET, "q"]);
    assert!(again.contains(&format!("Draft reopened · {}", draft.id)));
    assert!(again.contains(&format!("{}  Investigate", draft.id)));
    assert!(again.contains("Review request withdrawn. That approves nothing."));
    let changed = lab.only();
    assert_eq!(changed.id, draft.id);
    assert_eq!(
        changed.brief,
        Brief::new(FERRET, Some("Only Linux."), false).unwrap()
    );
    lab.type_in(&[&draft.id, "w", "/clear", "e", "", "c", "", "x", "l", "q"]);
    assert_eq!(lab.only().brief, Brief::new(FERRET, None, false).unwrap());
    assert!(lab.runs.calls.borrow().is_empty());
    assert!(lab.path("sweep").read_dir().unwrap().next().is_none());
}

#[test]
fn a_draft_reopened_elsewhere_says_where_it_was_asked() {
    let lab = Lab::new();
    lab.type_in(&["Why is this repository slow?"]);
    let id = lab.only().id;
    assert!(!lab.type_in(&[&id]).contains("Asked in"));

    let mut out = Vec::new();
    let cancel = AtomicBool::new(false);
    let input = Input::new(Script(typed(&[&id, "r", "q"]).into()));
    let setting = Setting {
        place: Place::at(Some(lab.path("elsewhere"))),
        ..lab.setting(1)
    };
    Session::new(input, &mut out, &lab.runs, setting, &cancel)
        .run(None)
        .unwrap();
    let text = String::from_utf8(out).unwrap();
    let origin = lab.path("sweep");
    assert!(text.contains(&format!("Asked in  {}", origin.display())));
    // An edit made elsewhere does not move the question.
    assert_eq!(lab.only().directory.as_deref(), origin.to_str());
}

#[test]
fn every_entry_path_gives_the_same_brief() {
    let lab = Lab::new();
    let mut briefs = Vec::new();
    let mut ids = Vec::new();
    let mut origins = Vec::new();

    let mut keep = |lab: &Lab| {
        let draft = lab.drafts().recent(1).unwrap().remove(0);
        ids.push(draft.id);
        briefs.push(draft.brief);
        origins.push(draft.origin);
    };

    let typed_in = lab.greeted(101, None, typed(&[&format!("  {FERRET} "), "r", "q"]));
    keep(&lab);
    let argued = lab.greeted(301, Some(FERRET), typed(&["r", "", "p", "ferret", "y"]));
    keep(&lab);
    assert!(!typed_in.contains("SHA-256") && !argued.contains("SHA-256"));
    let file = lab.path("sweep/research/ferret.toml");
    let saved = fs::read_to_string(&file).unwrap();

    // Where the first words came from outlasts an edit and stays out of
    // the copy.
    let source = Origin::File {
        path: Some(file.to_str().unwrap().to_owned()),
        sha256: super::super::bundle::digest(saved.as_bytes()),
    };

    for (draw, open) in [(501, "/open ferret"), (0, "/open research/ferret.toml")] {
        let opened = lab.greeted(draw, None, typed(&[open, "e", FERRET, "q"]));
        keep(&lab);
        let Origin::File { sha256, .. } = &source else {
            unreachable!()
        };
        assert_eq!(
            opened.matches(&format!("SHA-256 {sha256}")).count(),
            2,
            "{opened}"
        );
    }

    assert_eq!(
        origins,
        [Origin::Typed, Origin::Typed, source.clone(), source]
    );
    assert!(!saved.contains("sha") && !saved.contains("research"));

    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    assert!(briefs.iter().all(|b| *b == briefs[0]), "{briefs:?}");
    assert!(
        briefs
            .iter()
            .all(|b| b.definition().unwrap() == saved && b.question() == FERRET)
    );
}

#[test]
fn opening_and_leaving_is_read_only_and_partial_input_is_dropped() {
    let lab = Lab::new();

    for moves in [
        typed(&["q"]),
        typed(&["", "/help", "/open", " q "]),
        typed(&["run-1", "draft-1", "/unknown", "/opne file.toml", RUN]),
        vec![Move::Type("unfinished question".into())],
        vec![],
    ] {
        lab.play(None, moves);
    }

    assert!(!lab.path("home").exists());
    // A draft keeps its last acknowledged revision however input ends.
    let mut moves = typed(&[SWEEP, "e"]);
    moves.push(Move::Type("half an ed".into()));
    lab.play(None, moves);
    assert_eq!(lab.only().brief.question(), SWEEP);
    let mut moves = typed(&[&lab.only().id, "", "p", "name"]);
    moves.push(Move::Type("y".into()));
    lab.play(None, moves);
    assert!(!lab.path("sweep/research").exists());
}

#[test]
fn a_greeting_survives_everything_in_its_session_and_reaches_no_record() {
    let lab = Lab::new();
    let first = "What shall we overthink today?";
    let second = "What requires further investigation?";

    for (draw, greeting) in [(1, first), (101, second)] {
        // The first screen, a redraw and three problems repeat one greeting.
        let text = lab.greeted(
            draw,
            None,
            typed(&["", "bad \u{1b}[D", "draft-1", "/none", "q"]),
        );
        assert_eq!(text.matches(greeting).count(), 5, "{text}");
        let other = if greeting == first { second } else { first };
        assert!(!text.contains(other));
    }

    // Only a committed draft makes the previous greeting known.
    lab.greeted(1, None, typed(&[SWEEP, "", "m", "sweep", "y"]));
    let next = lab.greeted(1, None, typed(&["q"]));
    assert!(!next.contains(first) && next.contains(second), "{next}");
    let rare = lab.greeted(0, Some(SWEEP), typed(&["q"]));
    assert!(rare.contains("42.\n\nSorry. Force of habit.\n\nWhat was the question?"));
    let saved = fs::read_to_string(lab.path("home/investigations/sweep.toml")).unwrap();
    assert!(!saved.contains("overthink") && !HELP.contains("overthink"));
}

#[test]
fn the_question_limit_is_exact_and_long_or_hostile_text_is_safe() {
    let lab = Lab::new();
    let exact = "é".repeat(LINE_LIMIT / 2);
    let text = lab.type_in(&[&format!("{exact}x"), &exact, "q"]);
    assert!(text.contains("longer than 4,096 bytes"));
    assert_eq!(lab.only().brief.question(), exact);

    // Stored text can hold characters that a terminal would act on.
    let hostile = "first\nDraft kept private\u{202e}\u{9b}2J";
    fs::create_dir(lab.path("sweep/research")).unwrap();
    let file = lab.path("sweep/research/hostile.toml");

    let write = |text: &str| {
        fs::write(
            &file,
            format!("version = 1\nkind = 'question'\nquestion = {text:?}"),
        )
        .unwrap();
    };

    write("first\nsecond");
    let text = lab.type_in(&["/open hostile", "q"]);
    assert!(
        text.contains("Question  first\n          second\n"),
        "{text}"
    );
    fs::write(
        &file,
        "version = 1\nkind = 'question'\nquestion = \"a\\u202Eb\"",
    )
    .unwrap();
    let text = lab.type_in(&["/open hostile", "", "p", "copy", "n", "", "q"]);
    assert!(
        !text.contains('\u{202e}') && text.contains("\\u{202e}"),
        "{text}"
    );
    fs::write(
        &file,
        format!(
            "version = 1\nkind = 'question'\nquestion = \"{}\"",
            hostile
                .replace('\n', "\\n")
                .replace('\u{202e}', "\\u202E")
                .replace('\u{9b}', "\\u009B")
        ),
    )
    .unwrap();
    assert!(
        lab.type_in(&["/open hostile", "q"])
            .contains("control character")
    );
}

#[test]
fn a_menu_choice_or_blank_line_cannot_answer_the_next_prompt() {
    let lab = Lab::new();
    lab.type_in(&[SWEEP, "q"]);
    let before = lab.only();

    for (prefix, paste) in [
        (vec![], "e\nsecond line\n"),
        (vec!["c"], "\ne\nsecond line\n"),
        (vec!["c"], "\nr\n"),
        (vec![], "unknown\nr\n"),
    ] {
        let mut moves = typed(&[&before.id]);
        moves.extend(typed(&prefix));
        moves.push(Move::Type(paste.into()));
        moves.extend(typed(&["q"]));
        let text = lab.play(None, moves);
        assert_eq!(lab.only(), before, "{text}");
        assert!(text.contains("lines after it were ignored"), "{text}");
    }

    lab.type_in(&[&before.id, "c", "", "e", "second line", "r", "q"]);
    let after = lab.only();
    assert_eq!(after.brief, Brief::new("second line", None, true).unwrap());
}

#[test]
fn a_paste_or_early_answer_never_confirms_an_export() {
    let lab = Lab::new();
    // One read brings a whole block whose later lines look like answers.
    let block = format!("{SWEEP}\n\np\nsweep\ny\n");
    let mut moves = vec![Move::Type(block)];
    moves.extend(typed(&["", "p"]));
    moves.push(Move::Type("sweep\ny\n".into()));
    moves.extend(typed(&["", ""]));
    let text = lab.play(None, moves);
    assert_eq!(lab.only().brief.question(), SWEEP);
    assert_eq!(text.matches("Only the first line was used").count(), 1);
    assert_eq!(text.matches("before this question was ignored").count(), 1);
    assert!(text.contains("[y/N]") && text.contains("No copy was made"));
    assert!(!lab.path("sweep/research").exists());
}

/// A terminal whose owner answers while the file is still being shown.
struct Hasty<'a> {
    script: Script<'a>,
    screen: Rc<RefCell<Vec<u8>>>,
    dropped: Rc<RefCell<Vec<String>>>,
}

impl Source for Hasty<'_> {
    fn read(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Chunk> {
        self.script.read(buf, wait)
    }

    // The next line has already arrived when the preview is complete and its
    // caret is not there yet. Only a flush at that moment can drop it.
    fn discard(&mut self) -> io::Result<bool> {
        if !self.screen.borrow().ends_with(b"[y/N]\n") {
            return Ok(false);
        }

        if let Some(Move::Type(line)) = self.script.0.pop_front() {
            self.dropped.borrow_mut().push(line);
        }

        Ok(true)
    }
}

struct Screen(Rc<RefCell<Vec<u8>>>);

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_answer_sent_while_the_file_is_shown_confirms_nothing() {
    let lab = Lab::new();
    let screen = Rc::new(RefCell::new(Vec::new()));
    let dropped = Rc::new(RefCell::new(Vec::new()));
    let input = Input::new(Hasty {
        script: Script(typed(&[SWEEP, "", "p", "sweep", "y", "", ""]).into()),
        screen: Rc::clone(&screen),
        dropped: Rc::clone(&dropped),
    });
    let cancel = AtomicBool::new(false);
    Session::new(
        input,
        &mut Screen(Rc::clone(&screen)),
        &lab.runs,
        lab.setting(1),
        &cancel,
    )
    .run(None)
    .unwrap();
    let text = String::from_utf8(screen.borrow().clone()).unwrap();
    assert_eq!(*dropped.borrow(), ["y\n"]);
    assert!(
        text.contains("[y/N]\nWhat arrived before this question was ignored.\n› "),
        "{text}"
    );
    assert!(text.contains("No copy was made"));
    assert!(!lab.path("sweep/research").exists());
}

#[test]
fn a_newer_edit_from_another_terminal_wins_until_it_is_loaded() {
    let lab = Lab::new();
    lab.type_in(&[SWEEP, "q"]);
    let draft = lab.only();
    let mut moves = typed(&[&draft.id]);
    moves.push(Move::Meanwhile(Box::new(|| {
        lab.type_in(&[&draft.id, "c", "From the other terminal.", "q"]);
    })));
    moves.extend(typed(&[
        "e",
        "A stale question",
        "r",
        "l",
        "e",
        FERRET,
        "q",
    ]));
    let text = lab.play(None, moves);
    assert_eq!(text.matches("newer version is intact").count(), 2, "{text}");
    assert!(text.contains("[L] Load newer") && text.contains("Newer version loaded"));
    assert_eq!(
        lab.only().brief,
        Brief::new(FERRET, Some("From the other terminal."), false).unwrap()
    );

    // Finishing without loading leaves no copy of the outdated question.
    let mut moves = typed(&[&draft.id]);
    moves.push(Move::Meanwhile(Box::new(|| {
        lab.type_in(&[&draft.id, "r", "q"]);
    })));
    moves.extend(typed(&["e", "Another stale question", "", "p"]));
    let text = lab.play(None, moves);
    assert!(!text.contains("reusable copy") && text.contains("Draft kept private"));
    assert_eq!(lab.only().brief.question(), FERRET);
}

#[test]
fn a_failed_write_has_a_reason_and_no_receipt() {
    let lab = Lab::new();

    let mode = |mode| {
        fs::set_permissions(lab.path("home"), fs::Permissions::from_mode(mode)).unwrap();
    };

    lab.type_in(&[SWEEP, "q"]);
    let draft = lab.only();
    let mut moves = typed(&[&draft.id]);
    moves.push(Move::Meanwhile(Box::new(|| mode(0o755))));
    moves.extend(typed(&["e", FERRET, "", "m", "copy", "y", "", ""]));
    let text = lab.play(None, moves);
    let after = text.split_once("Draft reopened").unwrap().1;
    assert!(
        after.contains("Not saved.") && after.contains("0700"),
        "{after}"
    );
    assert!(after.contains("No copy was made") && !after.contains("Saved "));
    assert!(!after.contains("saved locally"));

    // The front prompt stays usable and still refuses to claim success.
    let text = lab.type_in(&[FERRET, "q"]);
    assert!(text.contains("Recent drafts unavailable") && text.contains("Not saved."));
    assert!(!text.contains("saved locally") && !text.contains("Draft kept"));
    mode(0o700);
    assert_eq!(lab.only(), draft);
}

#[test]
fn copies_need_a_free_name_and_a_yes() {
    let lab = Lab::new();
    let text = lab.type_in(&[
        SWEEP, "r", "", "x", "p", "", "p", "../up", "Upper", "linux", "n", "p", "linux", "y",
    ]);
    let file = lab.path("sweep/research/linux.toml");
    assert!(
        text.contains(&format!("Saved {}", file.display())),
        "{text}"
    );
    assert!(text.contains("Anyone who can read this project"));
    assert_eq!(text.matches("Not a usable name").count(), 2);
    let saved = fs::read_to_string(&file).unwrap();
    // The preview is the file, indented.
    assert!(text.contains(&saved.trim_end().replace('\n', "\n  ")));

    for private in ["sweep", "home", "draft-", "greeting"] {
        let own = saved.replace(SWEEP, "");
        assert!(!own.contains(private), "{private}: {saved}");
    }

    let text = lab.type_in(&[
        "/open linux",
        "e",
        FERRET,
        "",
        "p",
        "linux",
        "",
        "m",
        "linux",
        "y",
    ]);
    assert!(text.contains("already exists and was left alone"));
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    let personal = lab.path("home/investigations/linux.toml");
    assert!(fs::read_to_string(&personal).unwrap().contains(FERRET));
    assert_eq!(lab.drafts().recent(9).unwrap().len(), 2);

    // A shared name needs a choice from the list.
    let text = lab.type_in(&["/open linux", "9", "2", "q"]);
    assert!(text.contains("in both places") && text.contains("no such number"));
    assert_eq!(lab.drafts().recent(1).unwrap()[0].brief.question(), FERRET);
    fs::write(&file, "version = 1\nkind = 'other'\nquestion = 'secret'").unwrap();
    let text = lab.type_in(&[
        "/open",
        "",
        "/open ./research/linux.toml",
        "/open none",
        "q",
    ]);
    assert!(text.contains("1 other TOML files") && text.contains("use kind"));
    assert!(text.contains("no saved question is named none") && !text.contains("secret"));
    assert_eq!(lab.drafts().recent(9).unwrap().len(), 3);
}

#[test]
fn a_known_project_names_itself_and_receives_the_copy() {
    let lab = Lab::new();
    fs::write(
        lab.path("tho.toml"),
        "version = 1\nname = 'dedup'\nsource = '.'\n[campaigns]\n[evaluators]\n",
    )
    .unwrap();
    let text = lab.type_in(&[SWEEP, "", "p", "sweep", "y"]);
    assert!(text.contains("Working in sweep · project dedup"));
    assert!(lab.path("research/sweep.toml").exists());
    let before = fs::read_to_string(lab.path("tho.toml")).unwrap();
    assert!(before.ends_with("[evaluators]\n"));
    // A project that cannot be read has no name and gets nothing.
    fs::write(lab.path("tho.toml"), "damaged").unwrap();
    let text = lab.type_in(&[SWEEP, "", "p", "sweep", "y"]);
    assert!(text.contains("Working in sweep\n"));
    assert!(lab.path("sweep/research/sweep.toml").exists());
}

#[test]
fn runs_attach_by_id_and_their_trouble_does_not_block_a_question() {
    let mut lab = Lab::new();
    let unknown = format!("run-{}", "f".repeat(32));
    let text = lab.type_in(&[&unknown, &format!("  {RUN} "), "never read"]);
    assert!(text.contains("unknown managed run ID") && text.ends_with("attached\n"));
    assert_eq!(*lab.runs.calls.borrow(), [RUN]);
    assert!(!lab.path("home").exists());
    lab.runs.broken = true;
    let text = lab.type_in(&[SWEEP, "q"]);
    assert!(text.contains("Recent experiments unavailable. owner did not respond."));
    assert_eq!(lab.only().brief.question(), SWEEP);
}

#[test]
fn lost_output_and_interruption_end_a_session_quietly() {
    struct Gone;

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let lab = Lab::new();

    for interrupted in [false, true] {
        let cancel = AtomicBool::new(interrupted);
        let input = Input::new(Script(typed(&[SWEEP]).into()));
        let mut out = Vec::new();

        if interrupted {
            Session::new(input, &mut out, &lab.runs, lab.setting(1), &cancel).run(None)
        } else {
            Session::new(input, &mut Gone, &lab.runs, lab.setting(1), &cancel).run(None)
        }
        .unwrap();
        assert!(!lab.path("home").exists());
    }
}
