//! Lose the owner on either side of a prompt, and run two registered CLIs
//! that launch differently in one round.

use serde_json::json;

use super::*;

const POOL: &str = r#"
[providers.echo]
executable = "fixture-echo"
cli_version = "1.0.0"
[agents.third]
provider = "echo"
model = "fixture"
[pools.research]
agents = ["claude", "third"]
"#;

/// A checked Claude first and a direct Echo second, on an approved plan.
struct Round {
    f: Fixture,
    home: std::path::PathBuf,
    draft: String,
    proposal: String,
}

impl Round {
    fn new(login: &str) -> Self {
        let f = setup();
        let root = f.root.path();
        f.configure(&format!(
            "{}{POOL}",
            CLAUDE.replace("planner", "fixture-claude")
        ));
        let answer = json!({"version":1,"answer":{
            "kind":"hypothesis", "explanation":"From the top.",
            "prediction":"The last item is skipped.",
            "weakened_by":"One reader starts at the end.",
            "citations":[{"claim":"Second is on the next line.", "source_id":"s002",
                "first":2, "last":2, "quote":"second"}]
        }});
        let echo = format!(
            r#"#!/bin/sh
set -eu
IFS= read -r request || test -n "$request"
printf 'echo\n' >> "$PATH/calls"
printf '%s' '{answer}'
"#
        );

        for (name, script) in [("fixture-claude", login), ("fixture-echo", &echo)] {
            fs::write(root.join(name), script).unwrap();
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o700)).unwrap();
        }

        let home = root.join(".tho");
        let (draft, proposal) = fixture::reviewed(&home);
        decide(&home, &proposal, Choice::Approve);
        Self {
            f,
            home,
            draft,
            proposal,
        }
    }

    /// Authorize both agents, then close the terminal that asked.
    fn ask(&self) {
        let (mut master, mut client) = session(&self.f);

        for line in [
            &self.draft,
            "review",
            "perspectives",
            "Which order is clearer?",
            "all",
        ] {
            prompt(&mut master);
            writeln!(master, "{line}").unwrap();
        }

        let preview = prompt(&mut master);
        let check = "a private subscription check runs without the prompt";
        assert_eq!(preview.matches(check).count(), 1, "{preview}");
        writeln!(master, "{}", code(&preview)).unwrap();
        let receipt = prompt(&mut master);
        assert!(receipt.contains("Perspectives started"), "{receipt}");
        writeln!(master, "q").unwrap();
        assert!(client.wait().unwrap().success());
    }

    fn view(&self) -> String {
        Review::load(&self.home, &self.proposal)
            .unwrap()
            .perspectives(1)
    }

    fn assert_shows(&self, texts: &[&str]) {
        let view = self.view();

        for text in texts {
            assert!(view.contains(text), "{text}\n{view}");
        }
    }
}

#[test]
fn a_refused_login_beside_a_direct_agent_replays_without_either_cli() {
    let r = Round::new(&LOGIN.replace(r#""pro""#, r#""unknown""#));
    let approved = approval(&r.home, &r.proposal).unwrap();
    let plan = || Review::load(&r.home, &r.proposal).unwrap().show_plan(None);
    let before = plan();
    let mut owner = r.f.serve("");
    r.ask();
    let until = Instant::now() + Duration::from_secs(20);

    while !r.view().contains("1 of 2 replies") {
        assert!(Instant::now() < until, "{}", r.view());
        std::thread::sleep(Duration::from_millis(20));
    }

    let settled = [
        "claude · stopped before the prompt was sent",
        "third · Echo · fixture · cost rating unknown · hypothesis saved",
        "From the top.",
        "1 of 2 replies · incomplete coverage · cause unresolved · plan v1 unchanged",
        "Potentially billed 1 · stopped before sending 1 · not started 0",
    ];
    r.assert_shows(&settled);
    owner.stop(&r.f);
    // One login check, no Claude prompt and one Echo delivery.
    r.f.calls(&["checked", "echo"]);
    let shown = r.view();

    for name in ["fixture-claude", "fixture-echo", ".tho/environment.toml"] {
        fs::remove_file(r.f.root.path().join(name)).unwrap();
    }

    let mut next = r.f.serve("");
    assert_eq!(r.view(), shown);
    r.assert_shows(&settled);
    assert!(shown.find("claude · ").unwrap() < shown.find("third · ").unwrap());
    assert_eq!(plan(), before);
    assert_eq!(approval(&r.home, &r.proposal), Some(approved));
    next.stop(&r.f);
    r.f.calls(&["checked", "echo"]);
}

/// Only the saved mark separates a stopped login from a possible charge.
#[test]
fn an_owner_lost_around_the_send_starts_no_second_call_and_no_sibling() {
    for (point, calls, exposure) in [
        (
            "perspective-login",
            &["checked"][..],
            "Potentially billed 0 · stopped before sending 1 · not started 1",
        ),
        (
            "perspective-replied",
            &["checked", "called"][..],
            "Potentially billed 1 · stopped before sending 0 · not started 1",
        ),
    ] {
        let r = Round::new(LOGIN);
        let mut owner = r.f.serve(point);
        r.ask();
        owner.checkpoint(point);
        owner.crash();
        let lost = [
            "claude · owner lost or cleanup uncertain",
            "third · not started",
            exposure,
        ];
        r.assert_shows(&lost);
        let mut next = r.f.serve("");
        r.assert_shows(&lost);
        let refusal = format!("perspectives call for {} holds the execution slot", r.draft);
        finish(&mut r.f.client(SUBMIT), &refusal);
        account(&r.f, &r.draft, true, "Accounting recorded");
        r.assert_shows(&["claude · accounted for", "third · not started", exposure]);
        assert!(approval(&r.home, &r.proposal).is_some());
        next.stop(&r.f);
        r.f.calls(calls);
    }
}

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
