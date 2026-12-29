//! Count bytes before asking the checker to interpret the retained prefix.

mod attachment;
mod integrity;

use super::*;
use crate::experiment::execution::Invalid;
use assignment::TWO;
use exercise::{Feed, Reply, capture_for};

fn output(double: Double) -> Report {
    let root = tempfile::tempdir().unwrap();
    capture_for(root.path(), Fixture::Output, double).unwrap()
}

fn checked(report: &Report) -> Replay {
    let bundle = report.guard.bundle.as_ref().unwrap().as_bytes();
    replay(bundle, &digest(bundle)).unwrap()
}

#[test]
fn both_complete_strings_match_the_same_shared_reader() -> Result<()> {
    let report = output(Correct);
    let plan = &report.guard.plan;
    let controls = Fixture::Output.controls();
    assert_eq!(
        controls,
        [(ONE, r#"{"n": 1}"#, "holds"), (TWO, r#"{"n":2}"#, "holds")]
    );
    assert_eq!(HOLDS.len(), 70);
    // An independent reader-only control has room for BOTH complete
    // strings. No such limit is admissible to the observer.
    let mut pins = plan.pins();
    pins.run.stdout_bytes = 4097.try_into().unwrap();
    pins.policy = "reader-only".into();
    let evidence = freeze(&controls, pins.clone(), Fixture::Output.program(), "full")?;
    let mut receipts = report
        .guard
        .rows
        .iter()
        .map(|r| r.receipt.as_ref().unwrap());
    let (bytes, result) = evidence.submit(&mut Ledger::default(), |request, input| {
        let mut record = Record::decode(receipts.next().unwrap().raw.as_bytes()).unwrap();
        record.attempt = request.attempt.into();
        record.policy.clone_from(&pins.policy);

        if let Some(input) = input {
            let spaces = if input == controls[0].1 { 4026 } else { 4027 };
            let (_, _, full) = exercise::scripted(input, Correct)?;
            assert_eq!(full, [HOLDS, &vec![b' '; spaces]].concat());
            record.stdout = full;
            record.limits = pins.run;
            record.status = Status::Exit;
            record.code = Some(0);
            record.truncated = false;
        }

        Ok::<_, Error>(record.encode()?)
    })?;
    let reread = replay(&bytes, &digest(&bytes))?;

    for read in [result, reread] {
        assert_eq!(finding(&read).outcome(), controls::Outcome::Passed);
        assert_eq!(trial(&read, ONE).stdout.len(), 4096);
        assert_eq!(
            trial(&read, TWO).stdout,
            [trial(&read, ONE).stdout.as_slice(), b" "].concat()
        );
    }

    Ok(())
}

#[test]
fn identical_prefixes_have_different_receipts_and_judgments() -> Result<()> {
    let report = output(Correct);
    let guard = &report.guard;
    let read = checked(&report);
    let answer = finding(&read);
    assert_eq!(answer.program, "stdout.go");
    assert_eq!(answer.outcome(), controls::Outcome::Incomplete);
    assert_eq!(answer.decisive.as_deref(), Some(TWO));
    assert_eq!(answer.judgments[ONE], Judgment::Matched);
    assert!(
        matches!(&answer.judgments[TWO], Judgment::Incomplete(reason)
        if reason == "output_limit · cleanup confirmed · truncated")
    );
    let exact = trial(&read, ONE);
    let extra = trial(&read, TWO);
    assert_eq!(exact.stdout, [HOLDS, &[b' '; 4026]].concat());
    assert_eq!(exact.stdout, extra.stdout);
    assert!(exact.clean() && !extra.clean());
    assert!(extra.truncated && extra.status == Status::OutputLimit && extra.code.is_none());
    assert_eq!(
        guard.rows.iter().map(Row::groups).collect::<Vec<_>>(),
        [vec![41, 42], vec![43], vec![44]]
    );
    assert_eq!(guard.artifact(), Some(digest(exercise::LINKED)));
    assert_eq!(guard.disposal, Some(Disposal::Released));
    assert!(guard.cleaned);

    for (i, record) in [exact, extra].into_iter().enumerate() {
        let input = [br#"{"n": 1}"#.as_slice(), br#"{"n":2}"#][i];
        let row = &guard.rows[i + 1];
        let step = &row.steps[0];
        assert_eq!(record.source_sha256, answer.source_sha256);
        assert_eq!(record.artifact_sha256, guard.artifact());
        assert_eq!(record.input_sha256, Some(digest(input)));
        assert_eq!(record.cleanup, Cleanup::Confirmed);
        assert_eq!(record.stderr, SCRATCH);
        assert_eq!(step.before.storage(), (0, 0));
        assert_eq!(step.product, Some(Product::of_bytes(input)));
        assert_eq!(
            step.after.as_ref().unwrap().storage(),
            (input.len() as u64, PAGE)
        );
        assert_eq!(
            (step.stdout_discarded, step.stderr_discarded),
            (i as u64, 0)
        );
        assert_eq!(row.last_exit(), Some(Exit::Code(0)));
        assert!(row.kill_sent.is_none() && row.intervention.is_none() && row.disposed());
        assert!(row.output_request.is_none());
        assert_eq!(
            row.receipt.as_ref().unwrap().diagnostics.launches[0].end,
            "exit 0"
        );
    }

    let mut oversized = extra.clone();
    oversized.stdout.push(b' ');
    assert!(matches!(
        Record::decode(&oversized.encode()?),
        Err(Invalid::Oversized)
    ));
    let summary = exercise::check_output()?;
    assert!(summary.starts_with("SIMULATION ONLY · stdout enforcement behaved as expected\nChecker INCOMPLETE · 1 matched · 1 incomplete\n"));
    assert!(summary.contains("4 simulated starts · 3 receipts · 1 artifact · cleanup confirmed"));
    assert!(summary.contains("ARM64 output enforcement UNMEASURED · 0 real Go starts"));
    Ok(())
}

#[test]
fn only_byte_4097_stops_stdout_across_write_and_reap_boundaries() {
    for feed in [Feed::Together, Feed::Split, Feed::Drain] {
        for (reply, retained) in [
            (Reply::Short, 4095),
            (Reply::Exact, 4096),
            (Reply::Extra, 4096),
        ] {
            let report = output(Output(feed, reply));
            let read = checked(&report);
            let record = trial(&read, TWO);
            let row = &report.guard.rows[2];
            let step = &row.steps[0];
            let judgment = &finding(&read).judgments[TWO];
            let summary = report.summary().unwrap();
            let over = reply == Reply::Extra;
            assert_eq!(record.stdout, &trial(&read, ONE).stdout[..retained]);
            assert_eq!(record.stderr, SCRATCH);
            assert_eq!(record.truncated, over);
            assert_eq!(
                (step.stdout_discarded, step.stderr_discarded),
                (u64::from(over), 0)
            );
            assert_eq!(summary.starts_with("SIMULATION ONLY"), over, "{summary}");

            if !over {
                assert!(record.clean());
                assert_eq!(judgment, &Judgment::Matched);
                assert_eq!(step.capture, Some(Capture::Complete));
                assert!(summary.starts_with("HOLD"));
                continue;
            }

            assert_eq!(record.status, Status::OutputLimit);
            assert_eq!(record.code, None);
            assert!(matches!(judgment, Judgment::Incomplete(reason)
                if reason == "output_limit · cleanup confirmed · truncated"));
            assert_eq!(row.stop, Some(Stop::Output));

            if feed == Feed::Drain {
                assert_eq!(step.capture, Some(Capture::FinalDrain));
                assert_eq!(step.reaped, Some(Exit::Code(0)));
                assert!(row.output_request.is_none());
            } else {
                assert_eq!(step.capture, Some(Capture::BeforeReap));
                assert_eq!(step.reaped, Some(Exit::Signal(libc::SIGKILL)));
                assert!(row.output_request.as_ref().is_some_and(|r| r.sent));
            }
        }
    }
}

#[test]
fn an_output_request_is_not_a_wait_status() -> Result<()> {
    let report = output(Output(Feed::ExitRace, Reply::Extra));
    let row = &report.guard.rows[2];
    let step = &row.steps[0];
    assert_eq!(step.capture, Some(Capture::BeforeReap));
    assert!(row.output_request.as_ref().is_some_and(|r| r.sent));
    assert_eq!(step.reaped, Some(Exit::Code(0)));
    let read = checked(&report);
    assert_eq!(trial(&read, TWO).code, None);
    assert_eq!(trial(&read, TWO).status, Status::OutputLimit);
    let summary = report.summary()?;
    assert!(summary.starts_with("SIMULATION ONLY"));
    assert!(summary.contains("limit before reap · wait exit 0 · output stop request sent"));
    let artifact = report.guard.artifact().unwrap();
    let plan = &report.guard.plan;
    let verify = |row: &Row| report::verify::attempt(plan, 2, row, &artifact);
    let mut changed = row.clone();
    changed.steps[0].reaped = Some(Exit::Signal(libc::SIGTERM));
    assert!(verify(&changed).is_err());
    changed.steps[0].reaped = Some(Exit::Signal(libc::SIGKILL));
    verify(&changed)?;
    changed.output_request.as_mut().unwrap().sent = false;
    assert!(verify(&changed).is_err());
    changed.output_request = None;
    assert!(verify(&changed).is_err());
    Ok(())
}

#[test]
fn stderr_overflow_or_a_wrong_full_reply_cannot_satisfy_the_experiment() {
    let wrong = output(Output(Feed::Split, Reply::Wrong));
    let read = checked(&wrong);
    assert!(wrong.summary().unwrap().starts_with("HOLD"));
    assert!(matches!(
        finding(&read).judgments[TWO],
        Judgment::Mismatch(_)
    ));
    assert_eq!(trial(&read, TWO).stdout.len(), CAP);
    assert!(trial(&read, TWO).clean());
    let noisy = output(Output(Feed::Split, Reply::Stderr));
    let read = checked(&noisy);
    let step = &noisy.guard.rows[2].steps[0];
    assert_eq!(trial(&read, TWO).stderr.len(), 256);
    assert_eq!(step.stdout_discarded, 0);
    assert_eq!(step.stderr_discarded, 1);
    assert_eq!(trial(&read, ONE).stdout, trial(&read, TWO).stdout);
    assert!(matches!(
        finding(&read).judgments[TWO],
        Judgment::Incomplete(_)
    ));
    let summary = noisy.summary().unwrap();
    assert!(summary.starts_with("HOLD"));
    assert!(summary.contains("Checker INCOMPLETE · 1 matched · 1 incomplete"));
    assert!(summary.contains("0 B stdout / 1 B stderr"));
}

#[test]
fn a_failed_first_run_prevents_any_second_dispatch() -> Result<()> {
    for (double, result, receipts) in [
        (WrongFirst, "wrong", 2),
        (FirstOverflow, "output_limit", 2),
        (Cancel(1, true), "cancelled", 2),
        (LostBeforeReceipt, "charge possible", 1),
    ] {
        let dir = tempfile::tempdir()?;
        let report = capture_for(dir.path(), Fixture::Output, double)?;
        let summary = report.summary()?;
        assert!(
            summary.starts_with("HOLD") && summary.contains(result),
            "{summary}"
        );
        assert!(summary.contains("n-is-2 · 0 Started · unstarted"));
        assert_eq!(report.guard.rows.len(), 2);

        if double == Cancel(1, true) {
            let step = &report.guard.rows[1].steps[0];
            assert_eq!(step.capture, Some(Capture::Complete));
            assert!(step.stdout.is_empty() && step.stderr.is_empty() && !step.truncated);
        }

        assert_eq!(report.guard.disposal, Some(Disposal::Released));
        let saved = Snapshot::inspect(dir.path())?;
        let check = saved.current().unwrap();
        assert_eq!(check.groups, [vec![41, 42], vec![43]]);
        assert_eq!(check.records.len(), receipts);
        assert!(check.held() && check.bundle.is_none());
    }

    Ok(())
}
