//! Answers that arrive before, during and after a reusable copy preview.

use std::rc::Rc;

use super::*;

#[test]
fn only_the_fresh_project_code_can_make_a_copy() {
    for reply in ["y", "yes", "", "0000", "q"] {
        let lab = Lab::new();
        lab.type_in(&[SWEEP, "", "p", "trial", reply, ""]);
        assert!(!lab.path("sweep/research").exists(), "{reply}");
        assert_eq!(lab.only().brief.question(), SWEEP);
    }

    let lab = Lab::new();
    let text = lab.type_in(&[
        SWEEP, "", "p", "first", "", "p", "second", "4821", "p", "third", "4823",
    ]);
    assert!(!lab.path("sweep/research/first.toml").exists());
    assert!(!lab.path("sweep/research/second.toml").exists());
    let saved = fs::read_to_string(lab.path("sweep/research/third.toml")).unwrap();
    assert_eq!(saved, lab.only().brief.definition().unwrap());

    for code in ["4821", "4822", "4823"] {
        assert_eq!(text.matches(&format!("Type {code} to confirm")).count(), 1);
        assert!(!saved.contains(code));
    }
}

#[test]
fn a_paste_or_early_answer_never_confirms_an_export() {
    let lab = Lab::new();
    // One read brings a whole block whose later lines look like answers.
    let block = format!("{SWEEP}\n\np\nsweep\ny\n");
    let mut moves = vec![Move::Type(block)];
    moves.extend(typed(&["", "p"]));
    moves.push(Move::Type("sweep\n4821\n".into()));
    moves.extend(typed(&["", ""]));
    let text = lab.play(None, moves);
    assert_eq!(lab.only().brief.question(), SWEEP);
    assert_eq!(text.matches("Only the first line was used").count(), 1);
    assert_eq!(text.matches("before this question was ignored").count(), 1);
    assert!(text.contains("Type 4821 to confirm") && text.contains("No copy was made"));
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
        let screen = self.screen.borrow();

        if !screen.ends_with(b"will be able to read it.\n")
            && !screen.ends_with(b"stays in your private home.\n")
        {
            return Ok(false);
        }

        if let Some(Move::Type(line)) = self.script.0.pop_front() {
            self.dropped.borrow_mut().push(line);
        }

        Ok(true)
    }
}

#[derive(Default)]
struct Screen {
    visible: Rc<RefCell<Vec<u8>>>,
    pending: Vec<u8>,
    disconnect_at: Option<&'static str>,
}

impl Write for Screen {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self
            .disconnect_at
            .is_some_and(|marker| String::from_utf8_lossy(&self.pending).contains(marker))
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }

        self.visible.borrow_mut().append(&mut self.pending);
        Ok(())
    }
}

#[test]
fn losing_the_preview_or_prompt_prevents_export() {
    for marker in ["will contain", "Type 4821 to confirm"] {
        let lab = Lab::new();
        let mut screen = Screen {
            disconnect_at: Some(marker),
            ..Screen::default()
        };
        let input = Input::new(Script(typed(&[SWEEP, "", "p", "sweep", "4821"]).into()));
        let cancel = AtomicBool::new(false);
        Session::new(input, &mut screen, &lab.runs, lab.setting(1), &cancel)
            .run(None)
            .unwrap();
        assert!(String::from_utf8_lossy(&screen.pending).contains(marker));
        assert!(!lab.path("sweep/research").exists());
        assert_eq!(lab.only().brief.question(), SWEEP);
    }
}

#[test]
fn an_answer_sent_while_the_file_is_shown_confirms_nothing() {
    for (shelf, early, ready) in [
        (
            "p",
            "4821",
            "Save research/sweep.toml in this project?\nType 4821",
        ),
        (
            "m",
            "y",
            "Save investigations/sweep.toml in your private home? [y/N]",
        ),
    ] {
        let lab = Lab::new();
        let mut screen = Screen::default();
        let dropped = Rc::new(RefCell::new(Vec::new()));
        let input = Input::new(Hasty {
            script: Script(typed(&[SWEEP, "", shelf, "sweep", early, "", ""]).into()),
            screen: Rc::clone(&screen.visible),
            dropped: Rc::clone(&dropped),
        });
        let cancel = AtomicBool::new(false);
        Session::new(input, &mut screen, &lab.runs, lab.setting(1), &cancel)
            .run(None)
            .unwrap();
        let text = String::from_utf8(screen.visible.borrow().clone()).unwrap();
        assert_eq!(*dropped.borrow(), [format!("{early}\n")]);
        assert!(text.contains(&format!("{EARLY}{ready}")), "{text}");
        assert!(text.contains("No copy was made"));
        assert!(!lab.path("sweep/research").exists());
        assert!(!lab.path("home/investigations").exists());
    }
}

#[test]
fn a_late_name_conflict_needs_a_new_preview_and_code() {
    let lab = Lab::new();
    let path = lab.path("sweep/research/taken.toml");
    let mut moves = typed(&[SWEEP, "", "p", "taken"]);
    moves.push(Move::Meanwhile(Box::new(|| {
        fs::create_dir(lab.path("sweep/research")).unwrap();
        fs::write(&path, "keep me").unwrap();
    })));
    moves.extend(typed(&["4821", "other", "4821", "p", "last", "4823"]));
    let text = lab.play(None, moves);
    assert!(text.contains("already exists and was left alone"), "{text}");
    assert_eq!(text.matches("will contain").count(), 3);
    assert_eq!(fs::read_to_string(path).unwrap(), "keep me");
    assert!(!lab.path("sweep/research/other.toml").exists());
    assert!(lab.path("sweep/research/last.toml").is_file());
}

#[test]
fn long_replies_and_failed_exports_consume_the_code() {
    let lab = Lab::new();
    let folder = lab.path("sweep/research");
    fs::write(&folder, "keep me").unwrap();
    let mut moves = typed(&[
        SWEEP,
        "",
        "p",
        "name",
        &"0".repeat(LINE_LIMIT + 1),
        "p",
        "name",
        "4822",
    ]);
    moves.push(Move::Meanwhile(Box::new(|| {
        assert_eq!(fs::read_to_string(&folder).unwrap(), "keep me");
        fs::remove_file(&folder).unwrap();
    })));
    moves.extend(typed(&["p", "name", "4822", ""]));
    let text = lab.play(None, moves);
    assert_eq!(text.matches("will contain").count(), 3, "{text}");
    assert!(
        text.contains("longer than") && text.contains("real directory"),
        "{text}"
    );
    assert!(!folder.exists());
}

#[test]
fn a_new_revision_blocks_finish_even_if_the_edit_was_undone() {
    let lab = Lab::new();
    lab.type_in(&[SWEEP, "q"]);
    let draft = lab.only();
    let mut moves = typed(&[&draft.id]);
    moves.push(Move::Meanwhile(Box::new(|| {
        lab.type_in(&[&draft.id, "r", "r", "q"]);
    })));
    moves.extend(typed(&["", "", "p", "stale", "4821"]));
    let text = lab.play(None, moves);
    assert!(text.contains("[L] Load newer version"), "{text}");
    assert!(!text.contains("Save a reusable copy"));
    assert_eq!(lab.only().brief, draft.brief);
    assert_ne!(lab.only(), draft);
    assert!(!lab.path("sweep/research").exists());
}

#[test]
fn a_review_change_during_confirmation_requires_a_new_preview() {
    for (shelf, folder, old, fresh) in [
        ("p", "sweep/research", "4821", "4822"),
        ("m", "home/investigations", "y", "yes"),
    ] {
        let lab = Lab::new();
        lab.type_in(&[SWEEP, "q"]);
        let draft = lab.only();
        let mut moves = typed(&[&draft.id, "", shelf, "old"]);
        moves.push(Move::Meanwhile(Box::new(|| {
            lab.type_in(&[&draft.id, "r", "q"]);
        })));
        moves.push(Move::Type(format!("{old}\n")));
        moves.push(Move::Meanwhile(Box::new(|| {
            assert!(!lab.path(folder).exists())
        })));
        moves.extend(typed(&["l", "", shelf, "new", fresh]));
        let text = lab.play(None, moves);
        assert!(text.contains("[L] Load newer version"), "{text}");
        assert_eq!(text.matches("will contain").count(), 2);
        assert!(!lab.path(folder).join("old.toml").exists());
        let saved = fs::read_to_string(lab.path(folder).join("new.toml")).unwrap();
        assert_eq!(saved, lab.only().brief.definition().unwrap());
        assert!(saved.contains("review_required = true"));
    }
}

#[test]
fn an_unreadable_draft_or_interruption_stops_a_confirmed_copy() {
    for interrupted in [false, true] {
        let lab = Lab::new();
        let cancel = AtomicBool::new(false);
        let mut moves = typed(&[SWEEP, "", "p", "copy"]);
        moves.push(Move::Meanwhile(Box::new(|| {
            if interrupted {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            } else {
                fs::set_permissions(lab.path("home"), fs::Permissions::from_mode(0o755)).unwrap();
            }
        })));
        moves.extend(typed(&["4821", ""]));
        let input = Input::new(Script(moves.into()));
        let mut out = Vec::new();
        Session::new(input, &mut out, &lab.runs, lab.setting(1), &cancel)
            .run(None)
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("Type 4821") && !text.contains("\nSaved "),
            "{text}"
        );
        assert!(!lab.path("sweep/research").exists());

        if !interrupted {
            assert!(
                text.contains("0700") && text.contains("No copy was made"),
                "{text}"
            );
        }
    }
}

#[test]
fn copies_need_a_free_name_and_confirmation() {
    let lab = Lab::new();
    let text = lab.type_in(&[
        SWEEP, "r", "", "x", "p", "", "p", "../up", "Upper", "linux", "n", "p", "linux", "4822",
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
    let text = lab.type_in(&[SWEEP, "", "p", "sweep", "4821"]);
    assert!(text.contains("Working in sweep · project dedup"));
    assert!(lab.path("research/sweep.toml").exists());
    let before = fs::read_to_string(lab.path("tho.toml")).unwrap();
    assert!(before.ends_with("[evaluators]\n"));
    // A project that cannot be read has no name and gets nothing.
    fs::write(lab.path("tho.toml"), "damaged").unwrap();
    let text = lab.type_in(&[SWEEP, "", "p", "sweep", "4821"]);
    assert!(text.contains("Working in sweep\n"));
    assert!(lab.path("sweep/research/sweep.toml").exists());
}
