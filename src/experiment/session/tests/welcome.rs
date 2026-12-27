//! The line owner, greeting draw, and consent boundaries stay in the
//! session regardless of which masthead was just shown.

use rustix::termios::Winsize;

use super::*;

fn kitty() -> Option<Display> {
    let size = Winsize {
        ws_col: 80,
        ws_row: 24,
        ws_xpixel: 800,
        ws_ypixel: 480,
    };
    Display::detect(size, |key| match key {
        "TERM" => Some("xterm-kitty".into()),
        "KITTY_WINDOW_ID" => Some("5".into()),
        _ => None,
    })
}

fn play(lab: &Lab, moves: Vec<Move<'_>>) -> String {
    let cancel = AtomicBool::new(false);
    let mut out = Vec::new();
    let input = Input::new(Script(moves.into()));
    let setting = Setting {
        display: kitty,
        ..lab.setting(0)
    };
    Session::new(input, &mut out, &lab.runs, setting, &cancel)
        .run(None)
        .unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn plain_keeps_the_exact_masthead_greeting_hints_and_caret() {
    let lab = Lab::new();
    let text = lab.greeted(0, None, typed(&["q"]));
    assert_eq!(
        text,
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
fn a_refresh_keeps_the_draw_and_an_attach_retires_both_placements_first() {
    let lab = Lab::new();
    let text = play(&lab, typed(&["", RUN]));
    assert_eq!(text.matches("Shallow Thought").count(), 2);
    assert_eq!(text.matches("What was the question?").count(), 2);
    assert_eq!(text.matches("Sorry. Force of habit.").count(), 2);
    assert_eq!(text.matches("42.").count(), 2);
    assert_eq!(text.matches("\x1b[0m\n› ").count(), 2);
    let parts: Vec<_> = text.split(CARET).collect();
    assert_eq!(parts.len(), 3);

    for tail in &parts[1..] {
        assert!(tail.starts_with("\x1b_Ga=d,"));
        assert_eq!(tail.matches("\x1b_Ga=d,").count(), 2);
    }

    assert!(text.ends_with("attached\n"));
    assert_eq!(&*lab.runs.calls.borrow(), &[RUN]);
    assert!(!lab.path("home").exists());
}

#[test]
fn later_lines_and_partial_input_cannot_answer_the_draft_menu() {
    let lab = Lab::new();
    let mut moves = vec![Move::Type("Why 界?\ng\n482\npartial".into())];
    moves.extend(typed(&["q"]));
    let text = play(&lab, moves);
    let (_, saved) = text.split_once("Draft saved locally").unwrap();
    assert!(saved.contains("No research has started."));
    assert!(saved.contains(&format!("{PASTED}{CARET}")));
    assert!(!saved.contains('\x1b'));
    assert_eq!(lab.only().brief.question(), "Why 界?");
    assert!(!lab.path("home/daemon.sock").exists());
    assert!(lab.runs.calls.borrow().is_empty());
}
