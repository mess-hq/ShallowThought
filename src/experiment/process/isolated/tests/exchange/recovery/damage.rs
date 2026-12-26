//! Missing or contradictory facts cannot shorten the history into a free slot.

use rusqlite::Connection;

use super::*;

const SECOND: &str = "x-trial-2";

#[test]
fn a_missing_or_inconsistent_slot_never_authorizes_work() {
    for damage in [
        "DELETE FROM slot",
        "DROP TABLE slot",
        "UPDATE slot SET attempt=NULL",
        "UPDATE slot SET attempt='other'",
        "UPDATE slot SET sha='changed'",
        "DELETE FROM facts WHERE number=(SELECT number FROM slot)",
        "DELETE FROM facts WHERE number=(SELECT number-1 FROM slot)",
        "UPDATE facts SET body=x'00' WHERE number=(SELECT number FROM slot)",
    ] {
        let root = new_slot();
        let dir = root.path();
        let (host, _root) = fixture(dir, &correct());
        let evidence = assignment(&host, &THREE, "x");

        let lost = execute(dir, host, evidence, |point| match point {
            Point::Returned(_, SECOND, _) => Err(Error::Interrupted),
            _ => Ok(()),
        });

        assert!(matches!(lost, Err(Error::Interrupted)));
        let db = Connection::open(dir.join(journal::NAME)).unwrap();
        db.execute_batch(damage).unwrap();
        let saved = Snapshot::inspect(dir).unwrap();
        assert!(saved.damaged, "{damage}");
        let check = saved.current().unwrap();
        assert_eq!(check.records.len(), 2);
        let trace = saved.trace();
        assert!(!trace.contains("never started"), "{damage}\n{trace}");
        assert!(trace.contains("Journal damaged · new work blocked"));
        assert!(
            check.unresolved() == Some(SECOND) || trace.contains("Unverified slot · x-trial-2")
        );
        assert!(matches!(run(dir, &THREE, "x"), Err(Error::Damaged)));
        assert!(matches!(run(dir, &THREE, "y"), Err(Error::Damaged)));
        assert!(matches!(Writer::open(dir), Err(Error::Damaged)));
        assert_eq!(starts(dir).len(), 4);
    }
}

#[test]
fn a_gap_before_the_active_attempt_keeps_both_leads() {
    let root = new_slot();
    let dir = root.path();
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");

    let lost = execute(dir, host, evidence, |point| match point {
        Point::Returned(_, SECOND, _) => Err(Error::Interrupted),
        _ => Ok(()),
    });

    assert!(matches!(lost, Err(Error::Interrupted)));
    let db = Connection::open(dir.join(journal::NAME)).unwrap();
    db.execute(
        "DELETE FROM facts WHERE number=(SELECT number-2 FROM slot)",
        [],
    )
    .unwrap();
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(saved.damaged);
    let trace = saved.trace();
    assert_eq!(saved.current().unwrap().unresolved(), Some("x-trial-1"));
    assert!(trace.contains("x-build · completed · record verified"));
    assert!(trace.contains("x-trial-1 · launch recorded"));
    assert!(trace.contains("Unverified slot · x-trial-2"), "{trace}");
    assert!(trace.contains("x-trial-2 · unknown · journal damaged"));
    assert!(!trace.contains("never started"));
    assert!(matches!(run(dir, &THREE, "x"), Err(Error::Damaged)));
    assert!(matches!(run(dir, &THREE, "y"), Err(Error::Damaged)));

    // The other direction also matters. If no facts can be read, the
    // surviving slot is only a lead and can never prove completion.
    db.execute_batch("DROP TABLE facts").unwrap();
    let missing = Snapshot::inspect(dir).unwrap();
    assert!(missing.damaged && missing.current().is_none());
    assert!(missing.trace().contains("Unverified slot · x-trial-2"));
    assert!(matches!(run(dir, &THREE, "y"), Err(Error::Damaged)));
    assert_eq!(starts(dir).len(), 4);
}

#[test]
fn a_live_writer_cannot_advance_over_a_deleted_checkpoint() {
    let root = new_slot();
    let dir = root.path();
    let (host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");
    let db = Connection::open(dir.join(journal::NAME)).unwrap();

    let refused = execute(dir, host, evidence, |point| {
        if let Point::Recorded("x-trial-1") = point {
            // Keep the current tip intact. The deleted fact was the start.
            db.execute(
                "DELETE FROM facts WHERE number=(SELECT number-1 FROM slot)",
                [],
            )?;
        }

        Ok(())
    });

    assert!(matches!(refused, Err(Error::Damaged)));
    let saved = Snapshot::inspect(dir).unwrap();
    assert!(saved.damaged);
    assert_eq!(saved.current().unwrap().unresolved(), Some("x-trial-1"));
    assert_eq!(saved.current().unwrap().records.len(), 1);
    assert_eq!(starts(dir).len(), 3);
}

#[test]
fn a_different_host_selection_cannot_spend_an_assignment() {
    let root = new_slot();
    let dir = root.path();
    let (mut host, _root) = fixture(dir, &correct());
    let evidence = assignment(&host, &THREE, "x");
    host.run.wall_ms = std::num::NonZeroU64::MIN;
    let refused = execute(dir, host, evidence, |_| Ok(()));
    assert!(matches!(refused, Err(Error::Checker(_))));
    assert!(Snapshot::inspect(dir).unwrap().current().is_none());
    assert!(starts(dir).is_empty());
}

#[test]
fn a_replaced_receipt_still_has_to_pass_the_checker() {
    let root = new_slot();
    let dir = root.path();
    let (host, _root) = fixture(dir, &assignment::zero_is_positive());
    let evidence = assignment(&host, &THREE, "x");

    let lost = execute(dir, host, evidence, |point| match point {
        Point::Recorded(SECOND) => Err(Error::Interrupted),
        _ => Ok(()),
    });

    assert!(matches!(lost, Err(Error::Interrupted)));
    let saved = Snapshot::inspect(dir).unwrap();
    let check = saved.current().unwrap();
    // Even an earlier wrong answer has no exchange verdict without the bundle.
    assert!(check.held() && check.bundle.is_none());
    assert_eq!(check.records.len(), 3);
    let db = Connection::open(dir.join(journal::NAME)).unwrap();

    for change in ["digest", "group", "diagnostics", "input"] {
        let mut last = check.records[2].clone();

        match change {
            "digest" => last.sha256 = digest(b"other"),
            "group" => last.diagnostics.launches[0].group += 1,
            "diagnostics" => last.diagnostics.launches[0].end = "exit 3".into(),
            _ => {
                let mut record = Record::decode(last.raw.as_bytes()).unwrap();
                record.input_sha256 = Some(digest(b"other"));
                last.raw = String::from_utf8(record.encode().unwrap()).unwrap();
                last.sha256 = digest(last.raw.as_bytes());
            }
        }

        replace_tail(&db, &Fact::Received(Box::new(last)));
        let damaged = Snapshot::inspect(dir).unwrap();
        assert!(damaged.damaged, "{change}");
        assert_eq!(damaged.current().unwrap().unresolved(), Some(SECOND));
        assert_eq!(damaged.current().unwrap().records.len(), 2);
        assert!(matches!(run(dir, &THREE, "y"), Err(Error::Damaged)));
    }

    assert_eq!(starts(dir).len(), 4);
}

// Give the altered receipt a matching journal checksum, leaving validation
// of the actual execution bytes and diagnostics to the checker.
fn replace_tail(db: &Connection, fact: &Fact) {
    let previous: String = db
        .query_row(
            "SELECT sha FROM facts WHERE number=(SELECT number-1 FROM slot)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let body = serde_json::to_vec(fact).unwrap();
    let sha = digest(&[previous.as_bytes(), &body].concat());
    db.execute(
        "UPDATE facts SET body=?,sha=? WHERE number=(SELECT number FROM slot)",
        (body, &sha),
    )
    .unwrap();
    db.execute("UPDATE slot SET sha=?", [&sha]).unwrap();
}
