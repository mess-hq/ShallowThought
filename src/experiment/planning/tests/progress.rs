//! A recorded deadline stop is authoritative even when wall time alone
//! cannot explain it. No test here needs to wait for the clock.

use super::*;

#[test]
fn planning_expiry_before_between_and_during_calls_never_restores_time() {
    for case in ["before", "between", "rollback", "elapsed", "deadline"] {
        let lab = Lab::new();
        let mut submission = lab.request();
        let mut journal = lab.admit(&submission).unwrap();
        let record = &mut journal.record;
        let start = record.accepted_ms;

        if case != "before" {
            record.begin(Role::Select, start).unwrap();
            let id = record.attempts[0].id.clone();
            let elapsed = if case == "elapsed" { 12_000 } else { 1 };

            let settled = match case {
                "rollback" => start - 1,
                "deadline" => record.deadline_ms,
                _ => start,
            };

            record
                .complete(
                    &id,
                    reply(CHOICE),
                    elapsed,
                    settled,
                    &mut submission.excerpts,
                )
                .unwrap();
        }

        if matches!(case, "before" | "between") {
            assert_eq!(record.stop, None);
            record.stop = Some(record::Stop::Expired);
        }

        assert_eq!(record.stop, Some(record::Stop::Expired));
        journal.save().unwrap();
        let report = questions::check_blocked_status(&lab.home, submission.id(), "stopped");
        assert_eq!(report["reason_code"], "deadline_expired");
        let planning = &report["providers"]["planning"];
        assert_eq!(planning["remaining_ms"], 0, "{case}");

        if case == "deadline" {
            assert_eq!(planning["elapsed_ms"], 12_000);
        } else {
            assert!(planning["elapsed_ms"].is_null(), "{case}");
        }
    }
}

#[test]
fn original_review_expiry_also_exhausts_the_planning_grant() {
    for case in ["skip", "rollback", "monotonic"] {
        let lab = Lab::new();
        let mut submission = lab.request();
        let mut journal = lab.admit(&submission).unwrap();
        let start = journal.record.accepted_ms;

        for (role, text) in [
            (Role::Select, CHOICE),
            (Role::Propose, &*responses::proposal().to_string()),
        ] {
            journal.record.begin(role, start).unwrap();
            journal.save().unwrap();
            let id = journal.record.attempts.last().unwrap().id.clone();
            journal
                .record
                .complete(&id, reply(text), 0, start, &mut submission.excerpts)
                .unwrap();
            journal.save().unwrap();
        }

        let job = journal
            .continuation()
            .unwrap()
            .admit(
                submission.launch.reviewer().unwrap(),
                lab.home.as_os_str(),
                false,
                case == "skip",
            )
            .unwrap();
        assert_eq!(job.is_none(), case == "skip");

        if let Some(job) = job {
            let settled = if case == "rollback" {
                0
            } else {
                job.deadline_ms - 1
            };

            job.finish(reply(QUESTION), 1, settled, case == "monotonic")
                .unwrap();
        }

        let report = questions::check_blocked_status(&lab.home, submission.id(), "review_required");
        assert_eq!(report["reason_code"], "deadline_expired", "{case}");
        let planning = &report["providers"]["planning"];
        assert_eq!(planning["remaining_ms"], 0, "{case}");
        assert!(planning["elapsed_ms"].is_null(), "{case}");
        assert_eq!(planning["receipts"], if case == "skip" { 2 } else { 3 });

        if case == "skip" {
            check_separate_review(&lab, &submission, planning);
        }
    }
}

fn check_separate_review(lab: &Lab, submission: &Submission, original: &serde_json::Value) {
    let role = review::Role::Methodology;
    let saved = review::Review::load(&lab.home, submission.id()).unwrap();
    let launch = Launches::fixture(submission.launch.reviewer.clone().unwrap(), role.need());
    let preview =
        review::Preview::freeze(&saved, &lab.home, role, "", launch, lab.home.clone().into())
            .unwrap();
    let (job, _, _) =
        review::Job::admit(&lab.home, preview.grant().unwrap(), "owner", "build").unwrap();
    job.finish(reply(QUESTION), 1, job.deadline_ms - 1, false)
        .unwrap();
    let report = questions::check_blocked_status(&lab.home, submission.id(), "review_required");
    assert_eq!(report["providers"]["total"]["receipts"], 3);
    assert_eq!(report["reason_code"], "review_missing");
    assert_eq!(&report["providers"]["planning"], original);
}
