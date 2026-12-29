//! The checker reads the frozen cases. The native verifier separately
//! determines whether the cause of the unfinished second case is proven.

use super::*;

pub(super) fn checker(
    guard: &Guard,
    audit: &Audit,
    checked: Option<&Replay>,
) -> Result<(bool, String)> {
    let [first, second] = Fixture::Output.controls().map(|c| c.0);
    let Some(checked) = checked else {
        return partial(guard, audit);
    };
    let [finding] = checked.findings.as_slice() else {
        return Err(Error::Damaged);
    };
    let judgments = &finding.judgments;
    let expected = finding.outcome() == controls::Outcome::Incomplete
        && finding.decisive.as_deref() == Some(second)
        && judgments.get(first) == Some(&Judgment::Matched)
        && matches!(judgments.get(second), Some(Judgment::Incomplete(_)));
    let matched = judgments
        .values()
        .filter(|j| **j == Judgment::Matched)
        .count();
    let incomplete = judgments
        .values()
        .filter(|j| matches!(j, Judgment::Incomplete(_)))
        .count();
    let mut out = format!(
        "{} · {matched} matched · {incomplete} incomplete",
        finding.outcome()
    );

    for (index, id) in [first, second].into_iter().enumerate() {
        if let Some(receipt) = audit.receipts.get(index + 1) {
            let record = Record::decode(receipt.raw.as_bytes()).map_err(|_| Error::Damaged)?;
            let judgment = judgments.get(id).ok_or(Error::Damaged)?;
            describe(&mut out, id, &record, judgment, guard.rows.get(index + 1));
        }
    }

    Ok((expected, out))
}

// Audit::replay has applied History to this exact prefix. A missing
// receipt cannot be recovered from the guard, even after a clean exit.
fn partial(guard: &Guard, audit: &Audit) -> Result<(bool, String)> {
    let mut out = String::from("no complete bundle");
    let evidence = Evidence::from_frozen(&guard.manifest)?;

    for (index, receipt) in audit.receipts.iter().enumerate().skip(1) {
        let id = Fixture::Output.controls()[index - 1].0;
        let delivery = receipt.delivery();
        let record = Record::decode(&delivery.bytes).map_err(|_| Error::Damaged)?;
        let activity = Activity::Recorded(Box::new(record.clone()), Box::new(delivery.notes));
        let judgment = evidence
            .judge_verified(id, &activity)
            .ok_or(Error::Damaged)?;
        describe(&mut out, id, &record, &judgment, guard.rows.get(index));
    }

    Ok((false, out))
}

fn describe(out: &mut String, id: &str, record: &Record, judgment: &Judgment, row: Option<&Row>) {
    let kept = match record.stdout.len() {
        CAP => "4,096".into(),
        size => size.to_string(),
    };

    write!(out, "\n  {id} · {kept} B stdout retained").unwrap();

    if let Some(step) = row.and_then(|row| row.steps.first()) {
        write!(out, " · {} B excess", step.stdout_discarded).unwrap();
    }

    let result = match judgment {
        Judgment::Matched => "matched",
        Judgment::Incomplete(reason) => reason,
        Judgment::Mismatch(_) => "wrong",
        Judgment::Rejected(_) => "rejected",
        Judgment::Unstarted(_) => "unstarted",
    };

    write!(out, " · {result}").unwrap();

    if let Some(row) = row {
        describe_wait(out, row);
    }
}

// An interrupted capture can have observed bytes even if no activity
// can be submitted to the checker. Label this evidence separately.
pub(super) fn unreceipted(out: &mut String, guard: &Guard, count: usize) {
    let [first, second] = Fixture::Output.controls().map(|c| c.0);
    let names = ["build", first, second];

    for (id, row) in names.into_iter().zip(&guard.rows).skip(count) {
        let Some(step) = row.steps.last() else {
            continue;
        };
        write!(
            out,
            "Guard only · {id} · {} B stdout / {} B stderr retained",
            step.stdout.len(),
            step.stderr.len()
        )
        .unwrap();
        describe_wait(out, row);
        out.push('\n');
    }
}

fn describe_wait(out: &mut String, row: &Row) {
    let wait = match row.last_exit() {
        Some(Exit::Code(code)) => format!("exit {code}"),
        Some(Exit::Signal(signal)) => format!("signal {signal}"),
        None => "unknown".into(),
    };

    let capture = match row.steps.last().and_then(|s| s.capture) {
        Some(Capture::Complete) => "complete",
        Some(Capture::BeforeReap) => "limit before reap",
        Some(Capture::FinalDrain) => "limit during final drain",
        None => "unconfirmed EOF",
    };

    let status = |sent| if sent { "sent" } else { "failed" };
    let stop = row
        .output_request
        .as_ref()
        .map_or("none recorded", |r| status(r.sent));
    write!(
        out,
        "\n    {capture} · wait {wait} · output stop request {stop}"
    )
    .unwrap();

    if let Some(sent) = row.kill_sent {
        write!(out, " · watchdog stop request {}", status(sent)).unwrap();
    }
}
