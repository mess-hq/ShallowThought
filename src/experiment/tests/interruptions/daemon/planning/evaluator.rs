//! Lose the owner, or the approval, on either side of the step that lets a
//! prompt leave. No path starts a second author.

use super::*;
use crate::experiment::planning::review::evaluator::Part;

const CLAUDE: &str = r#"
version = 1
worker = "claude"
[providers.claude]
executable = "planner"
cli_version = "2.1.353"
[agents.claude]
provider = "claude"
model = "claude-sonnet-4-6"
"#;

// Answers the login check, and records any call that carries a prompt.
const LOGIN: &str = r#"#!/bin/sh
set -eu
case "$*" in
    *"auth status --json")
        printf 'checked\n' >> "$PATH/calls"
        printf '%s' '{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"pro"}'
        ;;
    *) printf 'called\n' >> "$PATH/calls"; exit 3 ;;
esac
"#;

struct Approved {
    f: Fixture,
    home: std::path::PathBuf,
    draft: String,
    proposal: String,
}

impl Approved {
    fn new() -> Self {
        let f = setup();
        let home = f.root.path().join(".tho");
        let (draft, proposal) = fixture::reviewed(&home);
        decide(&home, &proposal, Choice::Approve);
        Self {
            f,
            home,
            draft,
            proposal,
        }
    }

    /// Authorize one call, then close the terminal that asked for it.
    fn prepare(&self) {
        let (mut master, mut client) = session(&self.f);

        for line in [&self.draft, "review", "prepare"] {
            prompt(&mut master);
            writeln!(master, "{line}").unwrap();
        }

        let preview = prompt(&mut master);
        assert!(preview.contains("Maximum       1 model call"), "{preview}");
        writeln!(master, "{}", code(&preview)).unwrap();
        let receipt = prompt(&mut master);
        assert!(receipt.contains("Evaluator requested"), "{receipt}");
        writeln!(master, "q").unwrap();
        assert!(client.wait().unwrap().success());
    }

    fn view(&self) -> String {
        let review = Review::load(&self.home, &self.proposal).unwrap();
        format!(
            "{}\n{}",
            review.evaluator(None, Part::Summary),
            review.evaluator(None, Part::History)
        )
    }

    fn assert_shows(&self, texts: &[&str]) {
        let view = self.view();

        for text in texts {
            assert!(view.contains(text), "{text}\n{view}");
        }
    }

    fn settled(&self, text: &str) {
        let until = Instant::now() + Duration::from_secs(20);

        while !self.view().contains(text) {
            assert!(Instant::now() < until, "{}", self.view());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn an_owner_lost_before_the_intent_leaves_nothing_to_account_for() {
    let a = Approved::new();
    let mut owner = a.f.serve("evaluator-admitted");
    a.prepare();
    owner.checkpoint("evaluator-admitted");
    a.assert_shows(&["queued"]);
    owner.crash();

    let mut next = a.f.serve("");
    a.assert_shows(&["stopped before an agent started", "Potentially billed 0"]);
    assert!(approval(&a.home, &a.proposal).is_some());
    a.f.calls(&[]);

    // The spent grant starts nothing. A new one starts one call.
    a.prepare();
    a.settled("Preparation 2 on plan v1");
    a.settled("reply refused");
    next.stop(&a.f);
    a.f.calls(&["called"]);
}

#[test]
fn an_owner_lost_after_the_intent_or_the_reply_needs_an_account() {
    for (point, calls) in [
        ("evaluator-intent", &[][..]),
        ("evaluator-replied", &["called"][..]),
    ] {
        let a = Approved::new();
        let mut owner = a.f.serve(point);
        a.prepare();
        owner.checkpoint(point);
        owner.crash();
        let mut next = a.f.serve("");
        a.assert_shows(&[
            "Its result and cost are unknown",
            "Potentially billed 1",
            "Nothing is retried",
        ]);
        let refusal = format!("evaluator call for {} holds the execution slot", a.draft);
        finish(&mut a.f.client(SUBMIT), &refusal);
        account(&a.f, &a.draft, true, "Accounting recorded");
        a.assert_shows(&["accounted for", "Potentially billed 1"]);
        assert!(approval(&a.home, &a.proposal).is_some());
        next.stop(&a.f);
        a.f.calls(calls);
    }
}

#[test]
fn a_withdrawal_before_the_intent_starts_no_process() {
    let a = Approved::new();
    let mut owner = a.f.serve("evaluator-admitted");
    a.prepare();
    owner.checkpoint("evaluator-admitted");
    decide(&a.home, &a.proposal, Choice::Withdraw);
    decide(&a.home, &a.proposal, Choice::Approve);
    owner.release();
    a.settled("stopped before an agent started");
    a.assert_shows(&[
        "Potentially billed 0",
        "its approval was withdrawn and a later decision replaced it",
    ]);
    owner.stop(&a.f);
    a.f.calls(&[]);
}

#[test]
fn a_reply_that_settles_after_a_withdrawal_is_history_only() {
    let a = Approved::new();
    let mut owner = a.f.serve("evaluator-replied");
    a.prepare();
    owner.checkpoint("evaluator-replied");
    decide(&a.home, &a.proposal, Choice::Withdraw);
    a.assert_shows(&["Historical · its approval was withdrawn"]);
    owner.release();
    a.settled("reply refused");
    a.assert_shows(&["Historical · its approval was withdrawn", "11 input"]);
    owner.stop(&a.f);
    a.f.calls(&["called"]);
}

/// The periodic check is off, so only the last step before sending can
/// notice what another process committed during the login check.
#[test]
fn the_step_before_sending_derives_the_approval_and_settings_again() {
    type Change = fn(&Approved);
    let changes: [(&str, Change); 3] = [
        ("its approval was withdrawn", |a| {
            decide(&a.home, &a.proposal, Choice::Withdraw);
        }),
        ("a later decision replaced it", |a| {
            decide(&a.home, &a.proposal, Choice::Withdraw);
            decide(&a.home, &a.proposal, Choice::Approve);
        }),
        ("For approved plan v1", |a| {
            a.f.configure(&CLAUDE.replace("sonnet-4-6", "opus-4-6"));
        }),
    ];

    for (reason, change) in changes {
        let a = Approved::new();
        a.f.configure(CLAUDE);
        fs::write(a.f.root.path().join("planner"), LOGIN).unwrap();
        let mut owner =
            a.f.configured("evaluator-login", &[("THO_TEST_UNWATCHED", "1")]);
        a.prepare();
        owner.checkpoint("evaluator-login");
        change(&a);
        owner.release();
        a.settled("stopped before the prompt was sent");
        a.assert_shows(&[reason, "Potentially billed 0"]);
        owner.stop(&a.f);
        a.f.calls(&["checked"]);
    }
}
