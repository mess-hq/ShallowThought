//! Lose the owner between a round's saved intent and its first process.

use super::*;

#[test]
fn a_saved_intent_alone_blocks_the_round_and_dispatches_nothing() {
    let f = setup();
    let agents = OPERATOR.replace("test-model", "first-model");
    f.configure(&format!(
        r#"{agents}
[agents.second]
provider = "codex"
model = "second-model"
[pools.research]
agents = ["codex", "second"]
"#
    ));
    let home = f.root.path().join(".tho");
    let (draft, proposal) = fixture::reviewed(&home);
    let mut owner = f.serve("perspective-intent");
    let (mut master, mut client) = session(&f);

    for line in [
        &draft,
        "review",
        "perspectives",
        "Which order is clearer?",
        "all",
    ] {
        prompt(&mut master);
        writeln!(master, "{line}").unwrap();
    }

    let preview = prompt(&mut master);
    assert!(
        preview.contains("2 calls with unknown cost rating · up to 1 at once"),
        "{preview}"
    );
    writeln!(master, "{}", code(&preview)).unwrap();
    let receipt = prompt(&mut master);
    assert!(receipt.contains("Perspectives started"), "{receipt}");
    owner.checkpoint("perspective-intent");
    writeln!(master, "q").unwrap();
    assert!(client.wait().unwrap().success());
    owner.crash();

    let view = || Review::load(&home, &proposal).unwrap().perspectives(1);
    assert!(view().contains("codex · owner lost or cleanup uncertain"));
    let mut next = f.serve("");

    // Nobody can prove that the first agent never started. The second did
    // not, so accounting names one possible charge and starts neither.
    for text in [
        "codex · owner lost or cleanup uncertain",
        "second · not started",
        "Potentially billed 1 · stopped before sending 0 · not started 1",
        "0 of 2 replies · incomplete coverage · cause unresolved",
    ] {
        assert!(view().contains(text), "{}", view());
    }

    let refusal = format!("perspectives call for {draft} holds the execution slot");
    finish(&mut f.client(SUBMIT), &refusal);
    account(&f, &draft, true, "Accounting recorded");
    assert!(view().contains("codex · accounted for"), "{}", view());
    let review = Review::load(&home, &proposal).unwrap();
    assert!(review.confirm(Choice::Approve, false).is_ok());
    next.stop(&f);
    f.calls(&[]);
}
