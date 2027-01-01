//! Lose the owner, or the approval, on either side of the step that lets a
//! prompt leave. No path starts a second author.

use super::*;
use crate::experiment::planning::review::evaluator::Part;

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

    /// Authorize one call, then close the client that asked for it.
    fn prepare(&self) {
        let mut client = Client::open(&self.f);
        client.load(&self.draft);
        let preview = client.call(json!({"op":"prepare"}));
        assert!(preview.contains("Maximum       1 model call"), "{preview}");
        client.submit();
        client.accepted("prepare-");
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
fn qualification_discovery_does_not_block_a_journal_commit() {
    let a = Approved::new();
    let command = format!("tho history {} qualification", a.proposal);
    let mut reader = a.f.observer(&command, "qualification-discovery");
    reader.checkpoint("qualification-discovery");

    // An owner committing another job cannot also answer the slot probe.
    // A reserved write lock alone would miss a lingering shared reader.
    let mut writer = Connection::open(a.home.join("drafts.sqlite3")).unwrap();
    writer.busy_timeout(Duration::ZERO).unwrap();
    let tx = writer.transaction().unwrap();
    assert_eq!(
        tx.execute("UPDATE session SET greeting='new'", []).unwrap(),
        1
    );
    tx.commit().unwrap();
    reader.release();
    assert_eq!(reader.exit_status().code(), Some(1));
    let reason = std::io::read_to_string(reader.0.stderr.as_mut().unwrap()).unwrap();
    assert!(reason.contains("No grant · 0 starts"), "{reason}");
    assert!(approval(&a.home, &a.proposal).is_some());
    a.f.calls(&[]);
}

#[test]
fn a_qualification_refusal_preserves_a_hot_draft_journal() {
    let a = Approved::new();
    let command = format!("tho history {} qualification", a.proposal);
    let mut reader = a.f.observer(&command, "qualification-discovery");
    reader.checkpoint("qualification-discovery");
    let [database, journal] = interrupt_draft_write(&a.home);
    reader.release();
    assert_eq!(reader.exit_status().code(), Some(1));
    let reason = std::io::read_to_string(reader.0.stderr.as_mut().unwrap()).unwrap();
    assert!(reason.contains("No grant · 0 starts"), "{reason}");
    assert!(fs::read(a.home.join("drafts.sqlite3")).unwrap() == database);
    assert!(fs::read(a.home.join("drafts.sqlite3-journal")).unwrap() == journal);
    assert!(!a.home.join("daemon.sock").exists());
    a.f.calls(&[]);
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
        account(&a.f, &a.draft, true);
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

/// Only the saved mark separates a stopped login from a possible charge.
#[test]
fn an_owner_lost_around_the_send_is_accounted_for_and_never_repeated() {
    for (point, calls, lost, accounted) in [
        (
            "evaluator-login",
            &["checked"][..],
            ["owner lost during the login check", "Potentially billed 0"],
            "accounted for. It was lost during the login check",
        ),
        (
            "evaluator-replied",
            &["checked", "called"][..],
            ["Its result and cost are unknown", "Potentially billed 1"],
            "accounted for. Its result and cost stay unknown",
        ),
    ] {
        let a = Approved::new();
        a.f.configure(CLAUDE);
        fs::write(a.f.root.path().join("planner"), LOGIN).unwrap();
        let mut owner = a.f.serve(point);
        a.prepare();
        owner.checkpoint(point);
        owner.crash();
        a.assert_shows(&lost);
        let mut next = a.f.serve("");
        a.assert_shows(&lost);
        let refusal = format!("evaluator call for {} holds the execution slot", a.draft);
        finish(&mut a.f.client(SUBMIT), &refusal);
        account(&a.f, &a.draft, true);
        a.assert_shows(&[accounted, lost[1]]);
        assert!(approval(&a.home, &a.proposal).is_some());
        next.stop(&a.f);
        a.f.calls(calls);
    }
}
