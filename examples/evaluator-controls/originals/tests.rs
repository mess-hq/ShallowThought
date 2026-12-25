use super::*;

fn recorded() -> Kept {
    serde_json::from_slice(include_bytes!("../recorded/originals.json")).unwrap()
}

fn again(kept: &Kept) -> Result<Vec<Reading>> {
    let bytes = serde_json::to_vec(kept).unwrap();
    replay(
        &bytes,
        &digest(&bytes),
        &kept.execution,
        &mut Ledger::default(),
    )
}

#[test]
fn a_different_recorded_build_recipe_is_refused() {
    let mut kept = recorded();
    let Execution::Real { recipe_sha256, .. } = &mut kept.execution else {
        panic!("expected a real rehearsal");
    };
    *recipe_sha256 = "0".repeat(64);
    assert!(matches!(again(&kept), Err(Error::Recipe)));
}

#[test]
fn a_failed_build_cannot_supply_an_answer_or_a_disagreement() {
    let mut kept = recorded();
    kept.programs[0].build.exit = Exit::Code(2);
    assert!(matches!(again(&kept), Err(Error::Controls(_))));

    for run in &mut kept.programs[0].runs {
        run.output = Capture::missing(Exit::NotStarted);
    }

    let readings = again(&kept).unwrap();
    let screen = render(&readings[..4]);
    assert_eq!(
        screen
            .matches("Not compared    build did not succeed (exit 2)")
            .count(),
        4
    );
    assert!(!screen.contains("Differs"));
}

#[test]
fn even_complete_stdout_cannot_speak_for_an_unsuccessful_run() {
    for exit in [
        Exit::TimedOut,
        Exit::Code(1),
        Exit::Stopped("signal 9".into()),
    ] {
        let mut kept = recorded();
        kept.programs[0].runs[0].output.exit = exit.clone();
        let readings = again(&kept).unwrap();
        let screen = render(&readings[..1]);
        assert!(screen.contains(&format!("Not compared    run did not succeed ({exit})")));
        assert!(!screen.contains("Program said") && !screen.contains("Differs"));
        assert!(screen.contains("Raw output      {"));
    }
}

#[test]
fn an_unreadable_answer_has_no_named_comparison() {
    let mut kept = recorded();
    kept.programs[0].runs[0].output = Capture::missing(Exit::Code(0));
    let readings = again(&kept).unwrap();
    assert!(render(&readings[..1]).contains("Not compared    unreadable output"));
}

/// The stop reason, the reported state and the raw output are all free text.
#[test]
fn a_line_break_in_an_original_answer_adds_no_row() {
    const FORGED: &str = "\u{1b}[2J\nPASSED THE LISTED CONTROLS";
    const ESCAPED: &str = r"\u{1b}[2J\nPASSED THE LISTED CONTROLS";

    let screen = |exit: Exit, stdout: String| {
        let mut kept = recorded();
        let output = &mut kept.programs[1].runs[0].output;
        output.exit = exit;
        output.stdout = Stream::Text(stdout);
        render(&again(&kept).unwrap())
    };

    let answer = |state: &str| serde_json::json!({ "mirrored": state }).to_string();
    let stopped = |why: &str| Exit::Stopped(why.into());

    for (forged, clean, row) in [
        (
            screen(stopped(&format!("signal 9{FORGED}")), answer("holds")),
            screen(stopped("signal 9"), answer("holds")),
            format!("Not compared    run did not succeed (stopped, signal 9{ESCAPED})"),
        ),
        (
            screen(Exit::Code(0), answer(&format!("holds{FORGED}"))),
            screen(Exit::Code(0), answer("holds")),
            format!("mirrored holds{ESCAPED}"),
        ),
        (
            screen(Exit::Code(0), format!("{}{FORGED}\n", answer("holds"))),
            screen(Exit::Code(0), "no answer\n".into()),
            format!("Raw output      {{\"mirrored\":\"holds\"}}{ESCAPED}"),
        ),
    ] {
        assert_eq!(forged.lines().count(), clean.lines().count(), "{forged}");
        assert!(forged.lines().any(|line| line.ends_with(&row)), "{forged}");
        assert!(!forged.contains('\u{1b}'));
    }
}

#[test]
fn a_full_stream_of_ordinary_text_is_shown_whole() {
    let screen = |length: usize| {
        let mut kept = recorded();
        kept.programs[0].runs[0].output.stdout = Stream::Text("r".repeat(length));
        render(&again(&kept).unwrap()[..1])
    };

    let whole = "r".repeat(64 * 1024);
    assert!(screen(whole.len()).ends_with(&format!("Raw output      {whole}\n")));
    assert!(screen(whole.len() + 1).ends_with(&format!("Raw output      {whole}…\n")));
}
