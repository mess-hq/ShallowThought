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
