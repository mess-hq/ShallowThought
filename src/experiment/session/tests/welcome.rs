use super::*;

fn rich() -> Welcome {
    Welcome::Rich {
        columns: 80,
        color: true,
    }
}

#[test]
fn the_plain_transcript_includes_the_original_whitespace_and_caret() {
    let lab = Lab::new();
    assert_eq!(
        lab.greeted(0, None, typed(&["q"])),
        format!(
            "Shallow Thought\nMinistry of Extremely Serious Science\nWorking in sweep\n\n\
            Recent experiments\n{RUN}  finished\n\n\
            42.\n\nSorry. Force of habit.\n\nWhat was the question?\n\n\
            Type a question to save a private draft. Enter a run or draft ID to return.\n\
            Type /open for a saved question or q then Enter to quit.\n\n› "
        )
    );
}

#[test]
fn refresh_and_notices_repeat_the_same_rich_question() {
    let lab = Lab::new();
    let mut out = Vec::new();
    let cancel = AtomicBool::new(false);
    let input = Input::new(Script(typed(&["", "/help", "/bad", "q"]).into()));
    let mut session = Session::new(input, &mut out, &lab.runs, lab.setting(0), &cancel);
    session.welcome = rich;
    session.run(None).unwrap();
    let text = String::from_utf8(out).unwrap();
    let rare = "  \x1b[1m42.\x1b[0m\n\n  \x1b[1mSorry. Force of habit.\x1b[0m\n\n  \x1b[1mWhat was the question?\x1b[0m";
    assert_eq!(text.matches(rare).count(), 4);
    assert_eq!(text.matches(RUN).count(), 2);
    assert!(text.contains(HELP) && text.contains("Unknown command"));
    assert!(text.ends_with("\x1b[0m\n\n› "));
    assert!(!lab.path("home").exists());
}

#[test]
fn failed_prompt_flush_cannot_accept_a_question() {
    #[derive(Default)]
    struct Broken {
        text: Vec<u8>,
    }

    impl Write for Broken {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.text.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            if self.text.windows(5).any(|part| part == b"/help") {
                return Err(io::Error::other("flush failed"));
            }

            Ok(())
        }
    }

    let lab = Lab::new();
    let mut out = Broken::default();
    let input = Input::new(Script(typed(&[SWEEP]).into()));
    let cancel = AtomicBool::new(false);
    let mut session = Session::new(input, &mut out, &lab.runs, lab.setting(1), &cancel);
    session.welcome = rich;
    assert!(
        session
            .run(None)
            .unwrap_err()
            .to_string()
            .contains("flush failed")
    );
    assert!(!String::from_utf8(out.text).unwrap().contains(CARET));
    assert!(!lab.path("home").exists());
}
